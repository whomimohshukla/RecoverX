use std::collections::HashMap;
use std::time::Instant;

use recoverx_core::cancel::ScanControl;
use recoverx_core::error::{RecoverxError, Result};
use recoverx_core::modules::block_reader::BlockReader;
use recoverx_core::modules::quick_scanner::{
    FileExtent, FileKind, Recoverability, RecoverableFile, ScanOptions, ScanResult, ScanStage,
};

use crate::util::{
    build_file, classify_unknown_file, elapsed_ms, extents_total, join_path, kind_from_magic,
    normalize_extents, read_up_to, report_progress, u16le, u32le,
};

const EXT4_EXTENTS_FL: u32 = 0x0008_0000;
const EXT4_EXT_MAGIC: u16 = 0xF30A;
const MAX_EXTENT_NODES: usize = 65_536;
const MAX_DIRECTORY_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Clone)]
struct ExtLayout {
    base_offset: u64,
    block_size: u64,
    blocks_count: u64,
    inodes_count: u32,
    inodes_per_group: u32,
    blocks_per_group: u32,
    inode_size: u32,
    desc_size: u32,
    group_count: u32,
    group_table_offset: u64,
}

impl ExtLayout {
    fn parse(sb: &[u8], base_offset: u64) -> Option<Self> {
        if sb.len() < 1024 || u16le(sb, 56) != Some(0xEF53) {
            return None;
        }
        let log_block_size = u32le(sb, 24)?;
        if log_block_size > 6 {
            return None;
        }
        let block_size = 1024u64 << log_block_size;
        let blocks_lo = u32le(sb, 4)? as u64;
        let blocks_hi = u32le(sb, 336).unwrap_or(0) as u64;
        let blocks_count = blocks_lo | (blocks_hi << 32);
        let inodes_count = u32le(sb, 0)?;
        let blocks_per_group = u32le(sb, 32)?;
        let inodes_per_group = u32le(sb, 40)?;
        let first_data_block = u32le(sb, 20)?;
        let rev_level = u32le(sb, 76).unwrap_or(0);
        let inode_size = if rev_level >= 1 {
            u32le(sb, 88).unwrap_or(128).max(128)
        } else {
            128
        };
        let incompat = u32le(sb, 96).unwrap_or(0);
        let is_64 = incompat & 0x80 != 0;
        let desc_size = if is_64 {
            u16le(sb, 254).unwrap_or(64).max(32) as u32
        } else {
            32
        };
        if blocks_count == 0
            || blocks_per_group == 0
            || inodes_per_group == 0
            || inode_size > 4096
            || desc_size > 4096
        {
            return None;
        }
        let data_blocks = blocks_count.saturating_sub(first_data_block as u64);
        let group_count = ((data_blocks + blocks_per_group as u64 - 1) / blocks_per_group as u64)
            .max(1)
            .min(u32::MAX as u64) as u32;
        let group_table_offset = base_offset.checked_add((first_data_block as u64 + 1) * block_size)?;
        Some(Self {
            base_offset,
            block_size,
            blocks_count,
            inodes_count,
            inodes_per_group,
            blocks_per_group,
            inode_size,
            desc_size,
            group_count,
            group_table_offset,
        })
    }

    fn block_offset(&self, block: u64) -> u64 {
        self.base_offset.saturating_add(block.saturating_mul(self.block_size))
    }
}

#[derive(Debug, Clone)]
struct GroupDescriptor {
    inode_table: u64,
    block_bitmap: u64,
}

#[derive(Debug, Clone)]
struct DirLink {
    parent: u32,
    name: String,
}

struct DeletedCandidate {
    ino: u32,
    size: u64,
    extents: Vec<FileExtent>,
    is_directory: bool,
}

pub fn scan_ext(
    reader: &mut dyn BlockReader,
    base_offset: u64,
    region_size: u64,
    options: &ScanOptions,
    control: &dyn ScanControl,
    scan_id: &str,
) -> Result<ScanResult> {
    let superblock = read_up_to(reader, base_offset.saturating_add(1024), 1024)?;
    let layout = ExtLayout::parse(&superblock, base_offset).ok_or_else(|| {
        RecoverxError::InvalidArgument("volume does not contain a valid ext2/3/4 superblock".to_string())
    })?;
    let started = Instant::now();
    let effective_region = region_size.min(reader.size_bytes().saturating_sub(base_offset).max(0));
    report_progress(control, started, ScanStage::ParsingFileSystem, 0, effective_region, 0);

    let mut bytes_processed = 0u64;
    let mut cancelled = false;
    let mut links: HashMap<u32, DirLink> = HashMap::new();
    let mut deleted: Vec<DeletedCandidate> = Vec::new();
    let mut descriptors: HashMap<u32, GroupDescriptor> = HashMap::new();

    for group in 0..layout.group_count {
        if control.is_cancelled() {
            cancelled = true;
            break;
        }
        let Some(desc) = read_group_descriptor(reader, &layout, group)? else {
            continue;
        };
        descriptors.insert(group, desc.clone());
        let first_ino = group * layout.inodes_per_group + 1;
        if first_ino > layout.inodes_count || desc.inode_table == 0 {
            continue;
        }
        let remaining = layout.inodes_count - (group * layout.inodes_per_group);
        let inodes_in_group = remaining.min(layout.inodes_per_group);
        let mut local = 0u32;
        while local < inodes_in_group {
            if control.is_cancelled() {
                cancelled = true;
                break;
            }
            let batch = (inodes_in_group - local).min(256) as usize;
            let offset = layout
                .block_offset(desc.inode_table)
                .saturating_add(local as u64 * layout.inode_size as u64);
            let chunk_len = batch * layout.inode_size as usize;
            let chunk = read_up_to(reader, offset, chunk_len)?;
            bytes_processed = bytes_processed.saturating_add(chunk.len() as u64);
            for index in 0..batch {
                let start = index * layout.inode_size as usize;
                let Some(inode) = chunk.get(start..start + layout.inode_size as usize) else {
                    break;
                };
                let ino = first_ino + local + index as u32;
                if ino <= 10 {
                    continue;
                }
                let mode = u16le(inode, 0).unwrap_or(0);
                let file_type = mode & 0xF000;
                let is_regular = file_type == 0x8000;
                let is_directory = file_type == 0x4000;
                if !is_regular && !is_directory {
                    continue;
                }
                let links_count = u16le(inode, 26).unwrap_or(0);
                let dtime = u32le(inode, 20).unwrap_or(0);
                if links_count > 0 && is_directory {
                    let dir_size = u32le(inode, 4).unwrap_or(0) as u64;
                    if dir_size > 0 {
                        let extents = parse_inode_extents(reader, &layout, inode, dir_size)?;
                        let data = read_extent_data(reader, &layout, &extents, dir_size)?;
                        bytes_processed = bytes_processed.saturating_add(data.len() as u64);
                        parse_directory_links(&data, ino, &mut links);
                    }
                    continue;
                }
                if links_count == 0 && dtime != 0 {
                    let size_lo = u32le(inode, 4).unwrap_or(0) as u64;
                    let size_hi = u32le(inode, 108).unwrap_or(0) as u64;
                    let size = if is_regular {
                        size_lo | (size_hi << 32)
                    } else {
                        size_lo
                    };
                    if is_directory && !options.include_directories {
                        continue;
                    }
                    let extents = parse_inode_extents(reader, &layout, inode, size)?;
                    if extents.is_empty() && size > 0 {
                        continue;
                    }
                    if is_directory && extents.is_empty() {
                        continue;
                    }
                    if is_regular || is_directory {
                        deleted.push(DeletedCandidate {
                            ino,
                            size,
                            extents,
                            is_directory,
                        });
                    }
                }
            }
            local += batch as u32;
            report_progress(
                control,
                started,
                ScanStage::EnumeratingEntries,
                bytes_processed,
                effective_region,
                deleted.len() as u64,
            );
        }
    }

    let mut files: Vec<RecoverableFile> = Vec::new();
    let mut next_id = 0u64;
    for candidate in deleted {
        if cancelled {
            break;
        }
        if candidate.extents.is_empty() && candidate.size > 0 {
            continue;
        }
        let link = links.get(&candidate.ino);
        let (name, original_path) = if let Some(link) = link {
            let parent_path = resolve_dir_path(link.parent, &links);
            (link.name.clone(), Some(join_path(&parent_path, &link.name)))
        } else {
            let (extension, _) = if candidate.size > 0 && !candidate.is_directory {
                let mut ext = "bin";
                if let Some(first) = candidate.extents.first() {
                    let probe_len = first.length_bytes.min(32) as usize;
                    if let Ok(bytes) = read_up_to(reader, first.offset_bytes, probe_len) {
                        if let Some((detected, _)) = kind_from_magic(&bytes) {
                            ext = detected;
                        }
                    }
                }
                (ext, ())
            } else {
                ("bin", ())
            };
            let name = if candidate.is_directory {
                format!("deleted_dir_{}", candidate.ino)
            } else {
                format!("deleted_inode_{}.{}", candidate.ino, extension)
            };
            (name, None)
        };
        let mut kind = if link.is_some() {
            crate::util::kind_from_extension(&name)
        } else if !candidate.is_directory {
            if let Some(first) = candidate.extents.first() {
                let probe_len = first.length_bytes.min(32) as usize;
                read_up_to(reader, first.offset_bytes, probe_len)
                    .ok()
                    .and_then(|bytes| kind_from_magic(&bytes).map(|(_, kind)| kind))
                    .unwrap_or(FileKind::Unknown)
            } else {
                FileKind::Unknown
            }
        } else {
            FileKind::Other
        };
        if kind == FileKind::Unknown {
            let (_, detected) = classify_unknown_file(reader, &candidate.extents);
            kind = detected;
        }
        let mut recoverability = if candidate.size == 0 {
            Recoverability::Excellent
        } else if extents_total(&candidate.extents) < candidate.size {
            Recoverability::Partial
        } else {
            Recoverability::Good
        };
        if recoverability == Recoverability::Good {
            if let Some(first) = candidate.extents.first() {
                let first_block = (first.offset_bytes.saturating_sub(layout.base_offset)) / layout.block_size;
                if let Some(true) = block_allocated(reader, &layout, &descriptors, first_block)? {
                    recoverability = Recoverability::Overwritten;
                }
            }
        }
        let id = format!("f{:06}", next_id);
        next_id += 1;
        let file = build_file(
            id,
            name,
            original_path,
            candidate.size,
            if candidate.is_directory { FileKind::Other } else { kind },
            if candidate.is_directory { Recoverability::Partial } else { recoverability },
            true,
            candidate.extents,
            None,
        );
        files.push(file);
    }

    report_progress(
        control,
        started,
        if cancelled { ScanStage::Cancelled } else { ScanStage::Completed },
        bytes_processed,
        effective_region,
        files.len() as u64,
    );
    Ok(ScanResult {
        scan_id: scan_id.to_string(),
        device_id: options.device_id.clone(),
        files,
        cancelled,
        bytes_scanned: bytes_processed,
        elapsed_ms: elapsed_ms(started),
    })
}

fn resolve_dir_path(ino: u32, links: &HashMap<u32, DirLink>) -> String {
    if ino == 2 {
        return "/".to_string();
    }
    let mut parts = Vec::new();
    let mut current = ino;
    for _ in 0..64 {
        if current == 2 {
            break;
        }
        let Some(link) = links.get(&current) else { break };
        parts.push(link.name.clone());
        current = link.parent;
        if current == 0 {
            break;
        }
    }
    if parts.is_empty() {
        "/".to_string()
    } else {
        parts.reverse();
        format!("/{}", parts.join("/"))
    }
}

fn parse_directory_links(data: &[u8], parent_ino: u32, links: &mut HashMap<u32, DirLink>) {
    let mut offset = 0usize;
    while offset + 8 <= data.len() {
        let Some(ino) = u32le(data, offset) else { break };
        let Some(rec_len) = u16le(data, offset + 4) else { break };
        let rec_len = rec_len as usize;
        let name_len = data[offset + 6] as usize;
        if rec_len < 8 || rec_len % 4 != 0 || offset + rec_len > data.len() {
            break;
        }
        if ino != 0 && name_len > 0 && name_len <= rec_len.saturating_sub(8) {
            let name_bytes = &data[offset + 8..offset + 8 + name_len];
            let name = String::from_utf8_lossy(name_bytes).to_string();
            if name != "." && name != ".." && !name.is_empty() && !links.contains_key(&ino) {
                links.insert(ino, DirLink { parent: parent_ino, name });
            }
        }
        offset += rec_len;
    }
}

fn read_group_descriptor(
    reader: &mut dyn BlockReader,
    layout: &ExtLayout,
    group: u32,
) -> Result<Option<GroupDescriptor>> {
    let offset = layout
        .group_table_offset
        .saturating_add(group as u64 * layout.desc_size as u64);
    let raw = read_up_to(reader, offset, layout.desc_size as usize)?;
    if raw.len() < 12 {
        return Ok(None);
    }
    let mut block_bitmap = u32le(&raw, 0).unwrap_or(0) as u64;
    let mut inode_table = u32le(&raw, 8).unwrap_or(0) as u64;
    if layout.desc_size >= 64 && raw.len() >= 44 {
        block_bitmap |= (u32le(&raw, 32).unwrap_or(0) as u64) << 32;
        inode_table |= (u32le(&raw, 40).unwrap_or(0) as u64) << 32;
    }
    if inode_table == 0 || inode_table >= layout.blocks_count {
        return Ok(None);
    }
    Ok(Some(GroupDescriptor {
        inode_table,
        block_bitmap,
    }))
}

fn block_allocated(
    reader: &mut dyn BlockReader,
    layout: &ExtLayout,
    descriptors: &HashMap<u32, GroupDescriptor>,
    block: u64,
) -> Result<Option<bool>> {
    if block >= layout.blocks_count || layout.blocks_per_group == 0 {
        return Ok(None);
    }
    let group = (block / layout.blocks_per_group as u64) as u32;
    let Some(desc) = descriptors.get(&group) else {
        return Ok(None);
    };
    if desc.block_bitmap == 0 {
        return Ok(None);
    }
    let bit = block % layout.blocks_per_group as u64;
    let byte_offset = desc.block_bitmap.saturating_mul(layout.block_size).saturating_add(bit / 8);
    let raw = read_up_to(reader, layout.base_offset.saturating_add(byte_offset), 1)?;
    Ok(raw.first().map(|byte| byte & (1 << (bit % 8)) != 0))
}

fn parse_inode_extents(
    reader: &mut dyn BlockReader,
    layout: &ExtLayout,
    inode: &[u8],
    size: u64,
) -> Result<Vec<FileExtent>> {
    if size == 0 || inode.len() < 100 {
        return Ok(Vec::new());
    }
    let flags = u32le(inode, 32).unwrap_or(0);
    let mut extents = Vec::new();
    if flags & EXT4_EXTENTS_FL != 0 {
        let header = &inode[40..100];
        if u16le(header, 0) == Some(EXT4_EXT_MAGIC) {
            let depth = u16le(header, 6).unwrap_or(0);
            let mut budget = MAX_EXTENT_NODES;
            walk_extent_node(reader, layout, header, depth, &mut extents, &mut budget)?;
        }
    } else {
        let needed_blocks = ((size + layout.block_size - 1) / layout.block_size)
            .min(1_000_000) as usize;
        let pointers: Vec<u32> = (0..15)
            .filter_map(|index| u32le(inode, 40 + index * 4))
            .collect();
        if pointers.len() == 15 {
            collect_legacy_blocks(reader, layout, inode, needed_blocks, &mut extents)?;
        }
    }
    Ok(normalize_extents(extents, size))
}

fn walk_extent_node(
    reader: &mut dyn BlockReader,
    layout: &ExtLayout,
    node: &[u8],
    depth: u16,
    extents: &mut Vec<FileExtent>,
    budget: &mut usize,
) -> Result<()> {
    if *budget == 0 || node.len() < 12 {
        return Ok(());
    }
    *budget -= 1;
    if u16le(node, 0) != Some(EXT4_EXT_MAGIC) {
        return Ok(());
    }
    let entries = u16le(node, 2).unwrap_or(0) as usize;
    let max_entries = ((node.len() - 12) / 12).min(entries);
    for index in 0..max_entries {
        let offset = 12 + index * 12;
        if depth == 0 {
            let length = u16le(node, offset + 4).unwrap_or(0);
            if length == 0 {
                continue;
            }
            let actual_len = if length > 32768 { length - 32768 } else { length } as u64;
            let start_hi = u16le(node, offset + 6).unwrap_or(0) as u64;
            let start_lo = u32le(node, offset + 8).unwrap_or(0) as u64;
            let physical = (start_hi << 32) | start_lo;
            if actual_len == 0 || physical >= layout.blocks_count {
                continue;
            }
            let byte_len = actual_len.saturating_mul(layout.block_size);
            let offset_bytes = layout.block_offset(physical);
            extents.push(FileExtent {
                offset_bytes,
                length_bytes: byte_len,
                sparse: false,
            });
        } else {
            let leaf_lo = u32le(node, offset + 4).unwrap_or(0) as u64;
            let leaf_hi = u16le(node, offset + 8).unwrap_or(0) as u64;
            let child = (leaf_hi << 32) | leaf_lo;
            if child == 0 || child >= layout.blocks_count {
                continue;
            }
            let child_data = read_up_to(reader, layout.block_offset(child), layout.block_size as usize)?;
            if child_data.len() < 12 {
                continue;
            }
            walk_extent_node(reader, layout, &child_data, depth - 1, extents, budget)?;
        }
    }
    Ok(())
}

fn collect_legacy_blocks(
    reader: &mut dyn BlockReader,
    layout: &ExtLayout,
    inode: &[u8],
    needed_blocks: usize,
    extents: &mut Vec<FileExtent>,
) -> Result<()> {
    let mut logical = 0usize;
    let direct: Vec<u32> = (0..12).filter_map(|index| u32le(inode, 40 + index * 4)).collect();
    for block in direct {
        if logical >= needed_blocks {
            break;
        }
        push_block_extent(layout, block, extents);
        logical += 1;
    }
    if logical >= needed_blocks {
        return Ok(());
    }

    let single_ptr = u32le(inode, 40 + 12 * 4).unwrap_or(0);
    collect_indirect_level(reader, layout, single_ptr, 1, needed_blocks, &mut logical, extents)?;
    if logical >= needed_blocks {
        return Ok(());
    }
    let double_ptr = u32le(inode, 40 + 13 * 4).unwrap_or(0);
    collect_indirect_level(reader, layout, double_ptr, 2, needed_blocks, &mut logical, extents)?;
    if logical >= needed_blocks {
        return Ok(());
    }
    let triple_ptr = u32le(inode, 40 + 14 * 4).unwrap_or(0);
    collect_indirect_level(reader, layout, triple_ptr, 3, needed_blocks, &mut logical, extents)?;
    Ok(())
}

fn collect_indirect_level(
    reader: &mut dyn BlockReader,
    layout: &ExtLayout,
    block: u32,
    level: u8,
    needed_blocks: usize,
    logical: &mut usize,
    extents: &mut Vec<FileExtent>,
) -> Result<()> {
    if *logical >= needed_blocks || block == 0 || block as u64 >= layout.blocks_count || level == 0 {
        return Ok(());
    }
    let pointers_per_block = (layout.block_size / 4) as usize;
    let data = read_up_to(reader, layout.block_offset(block as u64), layout.block_size as usize)?;
    for raw in data.chunks_exact(4) {
        if *logical >= needed_blocks {
            break;
        }
        let child = u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]);
        if level == 1 {
            if child != 0 {
                push_block_extent(layout, child, extents);
            }
            *logical += 1;
        } else {
            if child != 0 {
                collect_indirect_level(reader, layout, child, level - 1, needed_blocks, logical, extents)?;
            } else {
                // A hole for an entire indirect subtree; skip its logical span.
                let span = pointers_per_block.saturating_pow((level - 1) as u32);
                *logical = (*logical).saturating_add(span);
            }
        }
    }
    Ok(())
}

fn push_block_extent(layout: &ExtLayout, block: u32, extents: &mut Vec<FileExtent>) {
    if block == 0 || block as u64 >= layout.blocks_count {
        return;
    }
    extents.push(FileExtent {
        offset_bytes: layout.block_offset(block as u64),
        length_bytes: layout.block_size,
        sparse: false,
    });
}

fn read_extent_data(
    reader: &mut dyn BlockReader,
    _layout: &ExtLayout,
    extents: &[FileExtent],
    size: u64,
) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    let mut remaining = size.min(MAX_DIRECTORY_BYTES as u64);
    for extent in extents {
        if remaining == 0 {
            break;
        }
        let take = extent.length_bytes.min(remaining) as usize;
        let chunk = read_up_to(reader, extent.offset_bytes, take)?;
        data.extend_from_slice(&chunk);
        remaining = remaining.saturating_sub(chunk.len() as u64);
        if chunk.len() < take {
            break;
        }
    }
    Ok(data)
}
