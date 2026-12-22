use std::collections::HashMap;
use std::time::Instant;

use recoverx_core::cancel::ScanControl;
use recoverx_core::error::{RecoverxError, Result};
use recoverx_core::modules::block_reader::BlockReader;
use recoverx_core::modules::quick_scanner::{
    FileExtent, FileKind, Recoverability, RecoverableFile, ScanOptions, ScanResult, ScanStage,
};

use crate::util::{
    build_file, classify_unknown_file, elapsed_ms, extents_total, join_path, kind_from_extension,
    kind_from_magic, normalize_extents, read_up_to, report_progress, u16le, u32le, u64le,
};

const MFT_BATCH_RECORDS: u64 = 64;
const MAX_BITMAP_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug, Clone)]
struct NtfsLayout {
    base_offset: u64,
    bytes_per_sector: u32,
    sectors_per_cluster: u32,
    cluster_size: u64,
    total_sectors: u64,
    mft_lcn: u64,
    record_size: u32,
}

impl NtfsLayout {
    fn parse(boot: &[u8], base_offset: u64) -> Option<Self> {
        if boot.len() < 512 || &boot[3..11] != b"NTFS    " {
            return None;
        }
        let bytes_per_sector = u16le(boot, 11)? as u32;
        let sectors_per_cluster = boot[13] as u32;
        if !matches!(bytes_per_sector, 512 | 1024 | 2048 | 4096)
            || sectors_per_cluster == 0
            || !sectors_per_cluster.is_power_of_two()
        {
            return None;
        }
        let cluster_size = bytes_per_sector as u64 * sectors_per_cluster as u64;
        let total_sectors = u64le(boot, 40)?;
        let mft_lcn = u64le(boot, 48)?;
        let clusters_per_record = boot[64] as i8;
        let record_size = if clusters_per_record < 0 {
            1u32.checked_shl((-clusters_per_record) as u32).unwrap_or(0)
        } else {
            (clusters_per_record as u64).saturating_mul(cluster_size).min(u32::MAX as u64) as u32
        };
        if record_size < bytes_per_sector || record_size > 65_536 || !record_size.is_power_of_two() {
            return None;
        }
        Some(Self {
            base_offset,
            bytes_per_sector,
            sectors_per_cluster,
            cluster_size,
            total_sectors,
            mft_lcn,
            record_size,
        })
    }

    fn cluster_count(&self) -> u64 {
        if self.sectors_per_cluster == 0 {
            0
        } else {
            self.total_sectors / self.sectors_per_cluster as u64
        }
    }
}

#[derive(Debug, Clone)]
struct FileNameAttr {
    parent_ref: u64,
    name: String,
    namespace: u8,
}

#[derive(Debug, Clone)]
struct ParsedData {
    size: u64,
    extents: Vec<FileExtent>,
    inline_data: Option<Vec<u8>>,
    flags: u16,
}

#[derive(Debug, Clone)]
struct ParsedRecord {
    in_use: bool,
    is_directory: bool,
    names: Vec<FileNameAttr>,
    data: Option<ParsedData>,
}

#[derive(Debug)]
struct DeletedRecord {
    record_no: u64,
    names: Vec<FileNameAttr>,
    data: ParsedData,
    is_directory: bool,
}

pub fn scan_ntfs(
    reader: &mut dyn BlockReader,
    base_offset: u64,
    region_size: u64,
    options: &ScanOptions,
    control: &dyn ScanControl,
    scan_id: &str,
) -> Result<ScanResult> {
    let boot = read_up_to(reader, base_offset, 512)?;
    let layout = NtfsLayout::parse(&boot, base_offset).ok_or_else(|| {
        RecoverxError::InvalidArgument("volume does not contain a valid NTFS boot sector".to_string())
    })?;
    let started = Instant::now();
    let effective_region = region_size.min(reader.size_bytes().saturating_sub(base_offset).max(0));
    report_progress(control, started, ScanStage::ParsingFileSystem, 0, effective_region, 0);

    let record0_offset = base_offset.saturating_add(layout.mft_lcn.saturating_mul(layout.cluster_size));
    let raw0 = read_up_to(reader, record0_offset, layout.record_size as usize)?;
    let record0 = parse_record(raw0, &layout)
        .ok_or_else(|| RecoverxError::Protocol("could not parse NTFS $MFT record 0".to_string()))?;
    let mft_data = record0.data.ok_or_else(|| {
        RecoverxError::Protocol("NTFS $MFT record has no $DATA attribute".to_string())
    })?;
    if mft_data.inline_data.is_some() || mft_data.extents.is_empty() {
        return Err(RecoverxError::Protocol("NTFS $MFT data is not non-resident".to_string()));
    }
    let mft_size = mft_data.size;
    let mft_extents = mft_data.extents;
    let record_count = mft_size / layout.record_size as u64;

    // Cluster allocation bitmap from $Bitmap (MFT record 6) where available.
    let bitmap = load_cluster_bitmap(reader, &layout, &mft_extents, record_count);

    let mut bytes_processed = 0u64;
    let mut cancelled = false;
    let mut directories: HashMap<u64, (u64, String)> = HashMap::new();
    let mut deleted: Vec<DeletedRecord> = Vec::new();
    let mut record_no = 16u64;
    while record_no < record_count {
        if control.is_cancelled() {
            cancelled = true;
            break;
        }
        let batch_count = (record_count - record_no).min(MFT_BATCH_RECORDS);
        let batch_bytes = batch_count * layout.record_size as u64;
        let chunk = read_logical(
            reader,
            &mft_extents,
            record_no * layout.record_size as u64,
            batch_bytes as usize,
        )?;
        bytes_processed = bytes_processed.saturating_add(chunk.len() as u64);
        for index in 0..batch_count {
            let start = index as usize * layout.record_size as usize;
            let Some(raw) = chunk.get(start..start + layout.record_size as usize) else {
                break;
            };
            let current_no = record_no + index;
            let Some(record) = parse_record(raw.to_vec(), &layout) else {
                continue;
            };
            if record.names.is_empty() {
                continue;
            }
            if record.is_directory {
                if record.in_use {
                    if let Some(preferred) = preferred_name(&record.names) {
                        directories.insert(
                            current_no,
                            (preferred.parent_ref & 0x0000_FFFF_FFFF_FFFF, preferred.name.clone()),
                        );
                    }
                } else if options.include_directories {
                    if let Some(data) = record.data {
                        deleted.push(DeletedRecord {
                            record_no: current_no,
                            names: record.names,
                            data,
                            is_directory: true,
                        });
                    }
                }
                continue;
            }
            if record.in_use {
                continue;
            }
            let Some(data) = record.data else {
                continue;
            };
            if data.size > 0 && data.inline_data.is_none() && data.extents.is_empty() {
                continue;
            }
            deleted.push(DeletedRecord {
                record_no: current_no,
                names: record.names,
                data,
                is_directory: false,
            });
        }
        record_no += batch_count;
        report_progress(
            control,
            started,
            ScanStage::EnumeratingEntries,
            bytes_processed,
            effective_region,
            deleted.len() as u64,
        );
    }

    let mut files: Vec<RecoverableFile> = Vec::new();
    let mut next_id = 0u64;
    for record in deleted {
        if cancelled {
            break;
        }
        let preferred = preferred_name(&record.names);
        let parent_ref = preferred
            .map(|name| name.parent_ref & 0x0000_FFFF_FFFF_FFFF)
            .unwrap_or(5);
        let name = preferred
            .map(|name| name.name.clone())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| format!("deleted_mft_{}", record.record_no));
        let parent_path = resolve_directory_path(parent_ref, &directories);
        let original_path = Some(join_path(&parent_path, &name));

        let mut size = record.data.size;
        if let Some(inline) = &record.data.inline_data {
            if size == 0 {
                size = inline.len() as u64;
            }
        }
        let extents = record.data.extents.clone();
        let available = if record.data.inline_data.is_some() {
            size
        } else {
            extents_total(&extents)
        };
        let allocated = first_cluster_allocated(&layout, &bitmap, &extents);
        let recoverability = if record.is_directory {
            Recoverability::Partial
        } else if size == 0 {
            Recoverability::Excellent
        } else if available == 0 {
            Recoverability::Overwritten
        } else if record.data.flags & 0x4000 != 0 {
            Recoverability::Partial
        } else if record.data.flags & 0x0001 != 0 {
            Recoverability::Partial
        } else if allocated == Some(true) {
            Recoverability::Overwritten
        } else if available < size {
            Recoverability::Partial
        } else {
            Recoverability::Good
        };

        let mut kind = kind_from_extension(&name);
        if kind == FileKind::Unknown {
            if let Some(inline) = record.data.inline_data.as_ref() {
                if let Some((_, detected)) = kind_from_magic(inline) {
                    kind = detected;
                }
            } else {
                let (_, detected) = classify_unknown_file(reader, &extents);
                kind = detected;
            }
        }
        let id = format!("f{:06}", next_id);
        next_id += 1;
        let file = build_file(
            id,
            name,
            original_path,
            size,
            if record.is_directory { FileKind::Other } else { kind },
            recoverability,
            true,
            extents,
            record.data.inline_data,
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

fn load_cluster_bitmap(
    reader: &mut dyn BlockReader,
    layout: &NtfsLayout,
    mft_extents: &[FileExtent],
    record_count: u64,
) -> Option<Vec<u8>> {
    if record_count <= 6 {
        return None;
    }
    let bitmap_record = read_logical(
        reader,
        mft_extents,
        6 * layout.record_size as u64,
        layout.record_size as usize,
    )
    .ok()?;
    let parsed = parse_record(bitmap_record, layout)?;
    let data = parsed.data?;
    let needed = ((layout.cluster_count() + 7) / 8).min(MAX_BITMAP_BYTES) as usize;
    if needed == 0 {
        return None;
    }
    let bytes = if let Some(inline) = data.inline_data {
        inline
    } else {
        read_logical(reader, &data.extents, 0, needed).ok()?
    };
    if bytes.len() < needed.min(1) {
        return None;
    }
    Some(bytes)
}

fn first_cluster_allocated(
    layout: &NtfsLayout,
    bitmap: &Option<Vec<u8>>,
    extents: &[FileExtent],
) -> Option<bool> {
    let bitmap = bitmap.as_ref()?;
    let first = extents.iter().find(|extent| !extent.sparse)?;
    if first.offset_bytes < layout.base_offset {
        return None;
    }
    let cluster = (first.offset_bytes - layout.base_offset) / layout.cluster_size;
    let index = cluster as usize;
    let byte = *bitmap.get(index / 8)?;
    Some(byte & (1 << (index % 8)) != 0)
}

fn resolve_directory_path(record_no: u64, directories: &HashMap<u64, (u64, String)>) -> String {
    if record_no == 5 || record_no == 0 {
        return "/".to_string();
    }
    let mut parts = Vec::new();
    let mut current = record_no;
    for _ in 0..64 {
        if current == 5 || current == 0 {
            break;
        }
        let Some((parent, name)) = directories.get(&current) else {
            break;
        };
        parts.push(name.clone());
        current = *parent;
    }
    if parts.is_empty() {
        "/".to_string()
    } else {
        parts.reverse();
        format!("/{}", parts.join("/"))
    }
}

fn preferred_name(names: &[FileNameAttr]) -> Option<&FileNameAttr> {
    for namespace in [1u8, 3u8, 0u8, 2u8] {
        if let Some(name) = names.iter().find(|name| name.namespace == namespace) {
            return Some(name);
        }
    }
    names.first()
}

fn parse_record(mut raw: Vec<u8>, layout: &NtfsLayout) -> Option<ParsedRecord> {
    if raw.len() < layout.record_size as usize || &raw[0..4] != b"FILE" {
        return None;
    }
    raw.truncate(layout.record_size as usize);
    if !apply_fixups(&mut raw, layout.bytes_per_sector) {
        return None;
    }
    let flags = u16le(&raw, 22)?;
    let in_use = flags & 0x01 != 0;
    let is_directory = flags & 0x02 != 0;
    let first_attr = u16le(&raw, 20)? as usize;
    let mut names = Vec::new();
    let mut data: Option<ParsedData> = None;
    let mut offset = first_attr;
    let mut guard = 0usize;
    while offset + 16 <= raw.len() && guard < 4096 {
        guard += 1;
        let attr_type = u32le(&raw, offset)?;
        if attr_type == 0xFFFF_FFFF {
            break;
        }
        let attr_len = u32le(&raw, offset + 4)? as usize;
        if attr_len < 16 || offset + attr_len > raw.len() {
            break;
        }
        let attr = &raw[offset..offset + attr_len];
        let non_resident = attr[8] != 0;
        let name_len = attr[9] as usize;
        let name_offset = u16le(attr, 10).unwrap_or(0) as usize;
        let attr_flags = u16le(attr, 12).unwrap_or(0);
        let attr_name = if name_len > 0 && name_offset + name_len * 2 <= attr.len() {
            crate::util::utf16le_to_string(&attr[name_offset..name_offset + name_len * 2])
        } else {
            String::new()
        };

        if !non_resident {
            if let (Some(value_len), Some(value_offset)) = (u32le(attr, 16), u16le(attr, 20)) {
                let value_len = value_len as usize;
                let value_offset = value_offset as usize;
                if value_offset + value_len <= attr.len() {
                    let value = &attr[value_offset..value_offset + value_len];
                    if attr_type == 0x30 {
                        if let Some(name) = parse_file_name(value) {
                            names.push(name);
                        }
                    } else if attr_type == 0x80 && attr_name.is_empty() && data.is_none() {
                        data = Some(ParsedData {
                            size: value_len as u64,
                            extents: Vec::new(),
                            inline_data: Some(value.to_vec()),
                            flags: attr_flags,
                        });
                    }
                }
            }
        } else if attr_type == 0x80 && attr_name.is_empty() && data.is_none() {
            let run_offset = u16le(attr, 32)? as usize;
            let real_size = u64le(attr, 48)?;
            if run_offset <= attr.len() {
                let raw_runs = &attr[run_offset..];
                let extents = normalize_extents(
                    runs_to_extents(raw_runs, layout.base_offset, layout.cluster_size),
                    real_size,
                );
                data = Some(ParsedData {
                    size: real_size,
                    extents,
                    inline_data: None,
                    flags: attr_flags,
                });
            }
        }
        offset += attr_len;
    }
    Some(ParsedRecord {
        in_use,
        is_directory,
        names,
        data,
    })
}

fn apply_fixups(raw: &mut [u8], sector_size: u32) -> bool {
    if &raw[0..4] != b"FILE" {
        return false;
    }
    let Some(usa_offset) = u16le(raw, 4) else { return false };
    let Some(usa_count) = u16le(raw, 6) else { return false };
    let usa_offset = usa_offset as usize;
    let usa_count = usa_count as usize;
    if usa_count == 0 || usa_offset + usa_count * 2 > raw.len() {
        return false;
    }
    let usn = [raw[usa_offset], raw[usa_offset + 1]];
    let sector_count = usa_count - 1;
    for index in 0..sector_count {
        let end = (index + 1) * sector_size as usize;
        if end > raw.len() || end < 2 {
            break;
        }
        if raw[end - 2] != usn[0] || raw[end - 1] != usn[1] {
            return false;
        }
        let replacement_offset = usa_offset + 2 + index * 2;
        raw[end - 2] = raw[replacement_offset];
        raw[end - 1] = raw[replacement_offset + 1];
    }
    true
}

fn parse_file_name(value: &[u8]) -> Option<FileNameAttr> {
    if value.len() < 66 {
        return None;
    }
    let parent_ref = u64le(value, 0)?;
    let name_len = value[64] as usize;
    let namespace = value[65];
    if name_len == 0 || 66 + name_len * 2 > value.len() {
        return None;
    }
    let name = crate::util::utf16le_to_string(&value[66..66 + name_len * 2]);
    if name.is_empty() {
        return None;
    }
    Some(FileNameAttr {
        parent_ref,
        name,
        namespace,
    })
}

fn parse_runlist(bytes: &[u8]) -> (Vec<(u64, Option<u64>)>, bool) {
    let mut runs = Vec::new();
    let mut has_sparse = false;
    let mut offset = 0usize;
    let mut current_lcn: i64 = 0;
    while offset < bytes.len() {
        let header = bytes[offset];
        offset += 1;
        if header == 0 {
            break;
        }
        let length_size = (header & 0x0F) as usize;
        let offset_size = (header >> 4) as usize;
        if length_size == 0 || length_size > 8 || offset_size > 8 || offset + length_size + offset_size > bytes.len() {
            break;
        }
        let mut clusters = 0u64;
        for i in 0..length_size {
            clusters |= (bytes[offset + i] as u64) << (8 * i);
        }
        offset += length_size;
        if offset_size == 0 {
            has_sparse = true;
            runs.push((clusters, None));
        } else {
            let mut delta = 0i64;
            for i in 0..offset_size {
                delta |= (bytes[offset + i] as i64) << (8 * i);
            }
            if offset_size < 8 && (bytes[offset + offset_size - 1] & 0x80) != 0 {
                delta |= !0i64 << (offset_size * 8);
            }
            offset += offset_size;
            current_lcn = current_lcn.saturating_add(delta);
            if current_lcn < 0 {
                break;
            }
            runs.push((clusters, Some(current_lcn as u64)));
        }
    }
    (runs, has_sparse)
}

fn runs_to_extents(
    runlist: &[u8],
    base_offset: u64,
    cluster_size: u64,
) -> Vec<FileExtent> {
    let (runs, _) = parse_runlist(runlist);
    let mut extents = Vec::new();
    for (clusters, lcn) in runs {
        let length = clusters.saturating_mul(cluster_size);
        if length == 0 {
            continue;
        }
        match lcn {
            Some(lcn) => extents.push(FileExtent {
                offset_bytes: base_offset.saturating_add(lcn.saturating_mul(cluster_size)),
                length_bytes: length,
                sparse: false,
            }),
            None => extents.push(FileExtent {
                offset_bytes: 0,
                length_bytes: length,
                sparse: true,
            }),
        }
    }
    extents
}

fn read_logical(
    reader: &mut dyn BlockReader,
    extents: &[FileExtent],
    offset: u64,
    length: usize,
) -> Result<Vec<u8>> {
    if length == 0 {
        return Ok(Vec::new());
    }
    let mut output = Vec::with_capacity(length.min(16 * 1024 * 1024));
    let mut logical_start = 0u64;
    let mut cursor = offset;
    let end = offset.saturating_add(length as u64);
    for extent in extents {
        let logical_end = logical_start.saturating_add(extent.length_bytes);
        if cursor >= logical_end {
            logical_start = logical_end;
            continue;
        }
        if logical_start >= end {
            break;
        }
        let within = cursor.saturating_sub(logical_start);
        let available = extent.length_bytes.saturating_sub(within);
        let take = available.min(end.saturating_sub(cursor)) as usize;
        if extent.sparse {
            output.extend(std::iter::repeat(0u8).take(take));
        } else {
            let data = read_up_to(reader, extent.offset_bytes.saturating_add(within), take)?;
            output.extend_from_slice(&data);
            if data.len() < take {
                break;
            }
        }
        cursor = cursor.saturating_add(take as u64);
        logical_start = logical_end;
    }
    Ok(output)
}
