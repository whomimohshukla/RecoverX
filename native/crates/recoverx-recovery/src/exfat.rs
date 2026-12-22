use std::collections::HashSet;
use std::time::Instant;

use recoverx_core::cancel::ScanControl;
use recoverx_core::error::{RecoverxError, Result};
use recoverx_core::modules::block_reader::BlockReader;
use recoverx_core::modules::quick_scanner::{
    FileExtent, FileKind, Recoverability, RecoverableFile, ScanOptions, ScanResult, ScanStage,
};

use crate::util::{
    build_file, classify_unknown_file, elapsed_ms, extents_total, join_path, kind_from_extension,
    normalize_extents, read_up_to, report_progress, u32le, u64le,
};

const MAX_DIR_BYTES: usize = 64 * 1024 * 1024;
const EXFAT_EOC: u32 = 0xFFFF_FFF8;
const EXFAT_BAD: u32 = 0xFFFF_FFF7;

#[derive(Debug, Clone)]
struct ExfatLayout {
    cluster_size: u64,
    fat_offset: u64,
    cluster_heap_offset: u64,
    cluster_count: u64,
    root_cluster: u32,
}

impl ExfatLayout {
    fn parse(boot: &[u8], base_offset: u64) -> Option<Self> {
        if boot.len() < 512 || &boot[3..11] != b"EXFAT   " {
            return None;
        }
        let bps_shift = boot[108] as u32;
        let spc_shift = boot[109] as u32;
        if !(9..=12).contains(&bps_shift) || spc_shift > 25 {
            return None;
        }
        let bytes_per_sector = 1u64 << bps_shift;
        let sectors_per_cluster = 1u64 << spc_shift;
        let fat_offset = base_offset.checked_add(u32le(boot, 80)? as u64 * bytes_per_sector)?;
        let cluster_heap_offset = base_offset.checked_add(u32le(boot, 88)? as u64 * bytes_per_sector)?;
        let cluster_count = u32le(boot, 92)? as u64;
        if cluster_count == 0 || cluster_count > 0xFFFF_FFF5 {
            return None;
        }
        let root_cluster = u32le(boot, 96)?;
        if root_cluster < 2 {
            return None;
        }
        Some(Self {
            cluster_size: bytes_per_sector * sectors_per_cluster,
            fat_offset,
            cluster_heap_offset,
            cluster_count,
            root_cluster,
        })
    }

    fn cluster_offset(&self, cluster: u32) -> Option<u64> {
        if cluster < 2 || cluster as u64 > self.cluster_count + 1 {
            return None;
        }
        self.cluster_heap_offset
            .checked_add((cluster as u64 - 2).checked_mul(self.cluster_size)?)
    }

    fn fat_entry(&self, reader: &mut dyn BlockReader, cluster: u32) -> Result<u32> {
        let offset = self.fat_offset.saturating_add(cluster as u64 * 4);
        let raw = read_up_to(reader, offset, 4)?;
        if raw.len() < 4 {
            return Ok(EXFAT_EOC);
        }
        Ok(u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]))
    }
}

pub fn scan_exfat(
    reader: &mut dyn BlockReader,
    base_offset: u64,
    region_size: u64,
    options: &ScanOptions,
    control: &dyn ScanControl,
    scan_id: &str,
) -> Result<ScanResult> {
    let boot = read_up_to(reader, base_offset, 512)?;
    let layout = ExfatLayout::parse(&boot, base_offset).ok_or_else(|| {
        RecoverxError::InvalidArgument("volume does not contain a valid exFAT boot sector".to_string())
    })?;
    let started = Instant::now();
    let bitmap = load_allocation_bitmap(reader, &layout)?;
    let reader_size = reader.size_bytes();
    let mut scanner = ExfatScanner {
        reader,
        layout,
        region_size: region_size.min(reader_size.saturating_sub(base_offset)),
        options,
        control,
        started,
        bytes_processed: 0,
        files: Vec::new(),
        next_id: 0,
        visited_dirs: HashSet::new(),
        bitmap,
        cancelled: false,
    };
    report_progress(control, started, ScanStage::ParsingFileSystem, 0, scanner.region_size, 0);
    let root_offset = scanner.layout.cluster_offset(scanner.layout.root_cluster).ok_or_else(|| {
        RecoverxError::InvalidArgument("exFAT root cluster is outside the volume".to_string())
    })?;
    let _ = root_offset;
    let root_data = scanner.read_chain(scanner.layout.root_cluster, false, None)?;
    scanner.visited_dirs.insert(scanner.layout.root_cluster);
    scanner.scan_directory_data(&root_data, "/")?;
    report_progress(
        control,
        started,
        if scanner.cancelled { ScanStage::Cancelled } else { ScanStage::Completed },
        scanner.bytes_processed,
        scanner.region_size,
        scanner.files.len() as u64,
    );
    Ok(ScanResult {
        scan_id: scan_id.to_string(),
        device_id: options.device_id.clone(),
        files: scanner.files,
        cancelled: scanner.cancelled,
        bytes_scanned: scanner.bytes_processed,
        elapsed_ms: elapsed_ms(started),
    })
}

fn load_allocation_bitmap(reader: &mut dyn BlockReader, layout: &ExfatLayout) -> Result<Option<Vec<u8>>> {
    let mut data = read_chain_raw(reader, layout, layout.root_cluster, false, None)?;
    let mut offset = 0usize;
    let mut result = None;
    while offset + 32 <= data.len() {
        let entry = &data[offset..offset + 32];
        offset += 32;
        if entry[0] == 0x00 {
            break;
        }
        if entry[0] == 0x81 {
            let first_cluster = u32le(entry, 20).unwrap_or(0);
            let length = u64le(entry, 24).unwrap_or(0) as usize;
            if first_cluster >= 2 && length > 0 && length <= 16 * 1024 * 1024 {
                if let Ok(bitmap) = read_chain_raw(reader, layout, first_cluster, false, Some(length)) {
                    let mut bitmap = bitmap;
                    bitmap.truncate(length);
                    if !bitmap.is_empty() {
                        result = Some(bitmap);
                        break;
                    }
                }
            }
        }
    }
    data.clear();
    Ok(result)
}

fn read_chain_raw(
    reader: &mut dyn BlockReader,
    layout: &ExfatLayout,
    start_cluster: u32,
    no_fat_chain: bool,
    max_bytes: Option<usize>,
) -> Result<Vec<u8>> {
    let limit = max_bytes.unwrap_or(MAX_DIR_BYTES).min(MAX_DIR_BYTES);
    let mut data = Vec::new();
    let mut cluster = start_cluster;
    let mut seen = HashSet::new();
    while cluster >= 2 && cluster < EXFAT_EOC && cluster != EXFAT_BAD {
        if data.len() >= limit || !seen.insert(cluster) {
            break;
        }
        let Some(offset) = layout.cluster_offset(cluster) else {
            break;
        };
        let chunk = read_up_to(reader, offset, layout.cluster_size as usize)?;
        let complete = chunk.len() == layout.cluster_size as usize;
        let remaining = limit.saturating_sub(data.len());
        data.extend_from_slice(&chunk[..chunk.len().min(remaining)]);
        if !complete || data.len() >= limit {
            break;
        }
        if no_fat_chain {
            cluster = cluster.checked_add(1).unwrap_or(EXFAT_EOC);
        } else {
            cluster = layout.fat_entry(reader, cluster)?;
            if cluster == 0 {
                break;
            }
        }
    }
    Ok(data)
}

struct ExfatScanner<'a> {
    reader: &'a mut dyn BlockReader,
    layout: ExfatLayout,
    region_size: u64,
    options: &'a ScanOptions,
    control: &'a dyn ScanControl,
    started: Instant,
    bytes_processed: u64,
    files: Vec<RecoverableFile>,
    next_id: u64,
    visited_dirs: HashSet<u32>,
    bitmap: Option<Vec<u8>>,
    cancelled: bool,
}

struct PendingSet {
    deleted: bool,
    attributes: u16,
    remaining_secondaries: u8,
    name_length: usize,
    no_fat_chain: bool,
    first_cluster: u32,
    data_length: u64,
    name_units: Vec<u16>,
}

impl<'a> ExfatScanner<'a> {
    fn read_chain(&mut self, start_cluster: u32, no_fat_chain: bool, max_bytes: Option<usize>) -> Result<Vec<u8>> {
        let limit = max_bytes.unwrap_or(MAX_DIR_BYTES).min(MAX_DIR_BYTES);
        let mut data = Vec::new();
        let mut cluster = start_cluster;
        let mut seen = HashSet::new();
        while cluster >= 2 && cluster < EXFAT_EOC && cluster != EXFAT_BAD {
            if data.len() >= limit || !seen.insert(cluster) {
                break;
            }
            let Some(offset) = self.layout.cluster_offset(cluster) else { break };
            let chunk = read_up_to(self.reader, offset, self.layout.cluster_size as usize)?;
            self.bytes_processed = self.bytes_processed.saturating_add(chunk.len() as u64);
            let complete = chunk.len() == self.layout.cluster_size as usize;
            let remaining = limit.saturating_sub(data.len());
            data.extend_from_slice(&chunk[..chunk.len().min(remaining)]);
            if !complete || data.len() >= limit {
                break;
            }
            if no_fat_chain {
                cluster = cluster.checked_add(1).unwrap_or(EXFAT_EOC);
            } else {
                cluster = self.layout.fat_entry(self.reader, cluster)?;
                if cluster == 0 {
                    break;
                }
            }
        }
        Ok(data)
    }

    fn scan_directory_data(&mut self, data: &[u8], dir_path: &str) -> Result<()> {
        let mut offset = 0usize;
        let mut pending: Option<PendingSet> = None;
        while offset + 32 <= data.len() {
            if self.control.is_cancelled() {
                self.cancelled = true;
                return Ok(());
            }
            let entry = &data[offset..offset + 32];
            offset += 32;
            let entry_type = entry[0];
            if entry_type == 0x00 {
                break;
            }
            if entry_type == 0x85 || entry_type == 0x05 {
                if let Some(set) = pending.take() {
                    self.finish_set(set, dir_path)?;
                }
                pending = Some(PendingSet {
                    deleted: entry_type == 0x05,
                    attributes: u32le(entry, 4).unwrap_or(0) as u16,
                    remaining_secondaries: entry[1],
                    name_length: 0,
                    no_fat_chain: false,
                    first_cluster: 0,
                    data_length: 0,
                    name_units: Vec::new(),
                });
                continue;
            }
            if entry_type == 0x81 || entry_type == 0x82 || entry_type == 0x83 || entry_type == 0xA0 {
                if let Some(set) = pending.take() {
                    self.finish_set(set, dir_path)?;
                }
                continue;
            }
            let Some(set) = pending.as_mut() else { continue };
            match entry_type {
                0xC0 | 0x40 => {
                    set.no_fat_chain = entry[1] & 0x02 != 0;
                    set.name_length = entry[3] as usize;
                    set.first_cluster = u32le(entry, 20).unwrap_or(0);
                    set.data_length = u64le(entry, 24).unwrap_or(0);
                    if set.remaining_secondaries > 0 {
                        set.remaining_secondaries -= 1;
                    }
                }
                0xC1 | 0x41 => {
                    for pair in entry[2..32].chunks_exact(2) {
                        let unit = u16::from_le_bytes([pair[0], pair[1]]);
                        set.name_units.push(unit);
                    }
                    if set.remaining_secondaries > 0 {
                        set.remaining_secondaries -= 1;
                    }
                }
                _ => {
                    continue;
                }
            }
            if set.remaining_secondaries == 0 {
                if let Some(done) = pending.take() {
                    self.finish_set(done, dir_path)?;
                    if self.cancelled {
                        return Ok(());
                    }
                }
            }
        }
        if let Some(done) = pending.take() {
            self.finish_set(done, dir_path)?;
        }
        report_progress(
            self.control,
            self.started,
            ScanStage::EnumeratingEntries,
            self.bytes_processed,
            self.region_size,
            self.files.len() as u64,
        );
        Ok(())
    }

    fn finish_set(&mut self, set: PendingSet, dir_path: &str) -> Result<()> {
        if set.remaining_secondaries > 0 || set.first_cluster < 2 {
            return Ok(());
        }
        let units = &set.name_units[..set.name_units.len().min(set.name_length.max(1))];
        let mut name = String::from_utf16_lossy(units);
        name = name.trim_matches('\u{0}').to_string();
        if name.is_empty() {
            name = format!("exfat-{}", self.next_id);
        }
        let is_directory = set.attributes & 0x10 != 0;
        if is_directory {
            if !set.deleted && self.visited_dirs.insert(set.first_cluster) {
                let child_path = join_path(dir_path, &name);
                let child_data = self.read_chain(set.first_cluster, set.no_fat_chain, None)?;
                self.scan_directory_data(&child_data, &child_path)?;
            } else if set.deleted && self.options.include_directories {
                self.push_candidate(&name, dir_path, 0, set.first_cluster, true, true, set.no_fat_chain)?;
            }
            return Ok(());
        }
        if set.deleted {
            self.push_candidate(
                &name,
                dir_path,
                set.data_length,
                set.first_cluster,
                false,
                true,
                set.no_fat_chain,
            )?;
        }
        Ok(())
    }

    fn cluster_allocated(&self, cluster: u32) -> Option<bool> {
        let bitmap = self.bitmap.as_ref()?;
        if cluster < 2 {
            return None;
        }
        let index = (cluster - 2) as usize;
        let byte = *bitmap.get(index / 8)?;
        Some(byte & (1 << (index % 8)) != 0)
    }

    fn push_candidate(
        &mut self,
        name: &str,
        dir_path: &str,
        size: u64,
        first_cluster: u32,
        is_directory: bool,
        deleted: bool,
        no_fat_chain: bool,
    ) -> Result<()> {
        let id = format!("f{:06}", self.next_id);
        self.next_id += 1;
        let original_path = Some(join_path(dir_path, name));
        if is_directory {
            self.files.push(build_file(
                id,
                name.to_string(),
                original_path,
                0,
                FileKind::Other,
                Recoverability::Partial,
                deleted,
                Vec::new(),
                None,
            ));
            return Ok(());
        }
        let mut extents = Vec::new();
        if first_cluster >= 2 && size > 0 {
            let max_clusters = ((size + self.layout.cluster_size - 1) / self.layout.cluster_size)
                .min(self.layout.cluster_count)
                .max(1);
            let mut cluster = first_cluster;
            let mut seen = HashSet::new();
            let mut produced = 0u64;
            while cluster >= 2 && cluster < EXFAT_EOC && cluster != EXFAT_BAD && produced < max_clusters {
                if !seen.insert(cluster) {
                    break;
                }
                let Some(offset) = self.layout.cluster_offset(cluster) else { break };
                extents.push(FileExtent {
                    offset_bytes: offset,
                    length_bytes: self.layout.cluster_size,
                    sparse: false,
                });
                produced += 1;
                if no_fat_chain {
                    cluster = cluster.checked_add(1).unwrap_or(EXFAT_EOC);
                } else {
                    let next = self.layout.fat_entry(self.reader, cluster)?;
                    if next == 0 || next >= EXFAT_EOC || next == EXFAT_BAD {
                        break;
                    }
                    cluster = next;
                }
            }
            extents = normalize_extents(extents, size);
        }
        let available = extents_total(&extents);
        let allocated = self.cluster_allocated(first_cluster);
        let recoverability = if size == 0 {
            Recoverability::Excellent
        } else if extents.is_empty() {
            Recoverability::Overwritten
        } else if allocated == Some(true) {
            Recoverability::Overwritten
        } else if available < size {
            Recoverability::Partial
        } else {
            Recoverability::Good
        };
        let mut kind = kind_from_extension(name);
        if kind == FileKind::Unknown {
            let (_, detected) = classify_unknown_file(self.reader, &extents);
            kind = detected;
        }
        let file = build_file(
            id,
            name.to_string(),
            original_path,
            size,
            kind,
            recoverability,
            deleted,
            extents,
            None,
        );
        self.files.push(file);
        Ok(())
    }
}
