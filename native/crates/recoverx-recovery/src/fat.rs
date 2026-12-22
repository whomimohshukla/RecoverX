use std::collections::HashSet;
use std::time::Instant;

use recoverx_core::cancel::ScanControl;
use recoverx_core::error::{RecoverxError, Result};
use recoverx_core::modules::block_reader::BlockReader;
use recoverx_core::modules::quick_scanner::{
    FileExtent, FileKind, Recoverability, RecoverableFile, ScanOptions, ScanResult, ScanStage,
};

use crate::filesystem::{detect_fat_kind, FsKind};
use crate::util::{
    build_file, classify_unknown_file, elapsed_ms, extents_total, join_path, kind_from_extension,
    normalize_extents, read_up_to, report_progress, u16le, u32le,
};

const MAX_FAT_CACHE_BYTES: u64 = 128 * 1024 * 1024;
const MAX_DIR_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct FatLayout {
    pub kind: FsKind,
    pub bytes_per_sector: u32,
    pub sectors_per_cluster: u32,
    pub reserved_sectors: u32,
    pub num_fats: u32,
    pub root_entries: u32,
    pub fat_size_sectors: u64,
    pub total_sectors: u64,
    pub root_cluster: u32,
    pub base_offset: u64,
    pub cluster_size: u64,
    pub fat_offset: u64,
    pub fat_size_bytes: u64,
    pub root_dir_offset: u64,
    pub root_dir_bytes: u64,
    pub data_offset: u64,
    pub cluster_count: u64,
}

impl FatLayout {
    pub fn parse(boot: &[u8], base_offset: u64) -> Option<Self> {
        let kind = detect_fat_kind(boot.len(), boot)?;
        let bytes_per_sector = u16le(boot, 11)? as u32;
        let sectors_per_cluster = boot[13] as u32;
        let reserved_sectors = u16le(boot, 14)? as u32;
        let num_fats = boot[16] as u32;
        let root_entries = u16le(boot, 17)? as u32;
        let total_sectors_16 = u16le(boot, 19)? as u64;
        let fat_size_16 = u16le(boot, 22)? as u64;
        let total_sectors_32 = u32le(boot, 32).unwrap_or(0) as u64;
        let fat_size_32 = u32le(boot, 36).unwrap_or(0) as u64;
        let total_sectors = if total_sectors_16 != 0 { total_sectors_16 } else { total_sectors_32 };
        let fat_size_sectors = if fat_size_16 != 0 { fat_size_16 } else { fat_size_32 };
        let root_cluster = if kind == FsKind::Fat32 {
            u32le(boot, 44).unwrap_or(0)
        } else {
            0
        };
        let bps = bytes_per_sector as u64;
        let spc = sectors_per_cluster as u64;
        let root_dir_sectors = ((root_entries as u64 * 32) + bps - 1) / bps;
        let fat_offset = base_offset.checked_add(reserved_sectors as u64 * bps)?;
        let fat_size_bytes = fat_size_sectors.checked_mul(bps)?;
        let root_dir_offset = fat_offset.checked_add(num_fats as u64 * fat_size_bytes)?;
        let root_dir_bytes = root_dir_sectors * bps;
        let data_offset = root_dir_offset.checked_add(root_dir_bytes)?;
        let data_sectors = total_sectors.checked_sub(reserved_sectors as u64 + num_fats as u64 * fat_size_sectors + root_dir_sectors)?;
        let cluster_count = data_sectors / spc;
        Some(Self {
            kind,
            bytes_per_sector,
            sectors_per_cluster,
            reserved_sectors,
            num_fats,
            root_entries,
            fat_size_sectors,
            total_sectors,
            root_cluster,
            base_offset,
            cluster_size: bps * spc,
            fat_offset,
            fat_size_bytes,
            root_dir_offset,
            root_dir_bytes,
            data_offset,
            cluster_count,
        })
    }

    pub fn cluster_offset(&self, cluster: u32) -> Option<u64> {
        if cluster < 2 || cluster as u64 > self.cluster_count + 1 {
            return None;
        }
        self.data_offset
            .checked_add((cluster as u64 - 2).checked_mul(self.cluster_size)?)
    }

    fn is_eoc(&self, value: u32) -> bool {
        match self.kind {
            FsKind::Fat12 => value >= 0x0FF8,
            FsKind::Fat16 => value >= 0xFFF8,
            FsKind::Fat32 => value & 0x0FFF_FFFF >= 0x0FFF_FFF8,
            _ => true,
        }
    }

    fn is_bad(&self, value: u32) -> bool {
        match self.kind {
            FsKind::Fat12 => value == 0x0FF7,
            FsKind::Fat16 => value == 0xFFF7,
            FsKind::Fat32 => value & 0x0FFF_FFFF == 0x0FFF_FFF7,
            _ => false,
        }
    }
}

struct FatTable {
    data: Option<Vec<u8>>,
}

impl FatTable {
    fn load(reader: &mut dyn BlockReader, layout: &FatLayout) -> Result<Self> {
        if layout.fat_size_bytes <= MAX_FAT_CACHE_BYTES {
            let data = read_up_to(reader, layout.fat_offset, layout.fat_size_bytes as usize)?;
            Ok(Self { data: Some(data) })
        } else {
            Ok(Self { data: None })
        }
    }

    fn entry(&self, reader: &mut dyn BlockReader, layout: &FatLayout, cluster: u32) -> Result<u32> {
        let raw = match &self.data {
            Some(data) => {
                let (start, len) = match layout.kind {
                    FsKind::Fat12 => ((cluster as usize * 3) / 2, 2usize),
                    FsKind::Fat16 => (cluster as usize * 2, 2usize),
                    FsKind::Fat32 => (cluster as usize * 4, 4usize),
                    _ => (0, 0),
                };
                if start + len > data.len() {
                    return Ok(if layout.is_eoc(0) { 0 } else { 0 });
                }
                data[start..start + len].to_vec()
            }
            None => {
                let (offset, len) = match layout.kind {
                    FsKind::Fat12 => (layout.fat_offset + (cluster as u64 * 3) / 2, 2usize),
                    FsKind::Fat16 => (layout.fat_offset + cluster as u64 * 2, 2usize),
                    FsKind::Fat32 => (layout.fat_offset + cluster as u64 * 4, 4usize),
                    _ => return Ok(0),
                };
                read_up_to(reader, offset, len)?
            }
        };
        let value = match layout.kind {
            FsKind::Fat12 => {
                if raw.len() < 2 {
                    return Ok(0);
                }
                let raw_value = u16::from_le_bytes([raw[0], raw[1]]) as u32;
                if cluster & 1 == 1 {
                    (raw_value >> 4) & 0x0FFF
                } else {
                    raw_value & 0x0FFF
                }
            }
            FsKind::Fat16 => {
                if raw.len() < 2 {
                    return Ok(0);
                }
                u16::from_le_bytes([raw[0], raw[1]]) as u32
            }
            FsKind::Fat32 => {
                if raw.len() < 4 {
                    return Ok(0);
                }
                u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]) & 0x0FFF_FFFF
            }
            _ => 0,
        };
        Ok(value)
    }
}

pub fn scan_fat(
    reader: &mut dyn BlockReader,
    base_offset: u64,
    region_size: u64,
    options: &ScanOptions,
    control: &dyn ScanControl,
    scan_id: &str,
) -> Result<ScanResult> {
    let boot = read_up_to(reader, base_offset, 512)?;
    let layout = FatLayout::parse(&boot, base_offset).ok_or_else(|| {
        RecoverxError::InvalidArgument("volume does not contain a valid FAT boot sector".to_string())
    })?;
    let table = FatTable::load(reader, &layout)?;
    let reader_size = reader.size_bytes();
    let started = Instant::now();
    let mut scanner = FatScanner {
        reader,
        layout,
        table,
        base_offset,
        region_size: region_size.min(reader_size.saturating_sub(base_offset)),
        options,
        control,
        started,
        bytes_processed: 0,
        files: Vec::new(),
        next_id: 0,
        visited_dirs: HashSet::new(),
        cancelled: false,
    };
    report_progress(
        control,
        started,
        ScanStage::ParsingFileSystem,
        0,
        scanner.region_size,
        0,
    );
    scanner.scan_root()?;
    let stage = if scanner.cancelled {
        ScanStage::Cancelled
    } else {
        ScanStage::Completed
    };
    report_progress(
        control,
        started,
        stage,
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

struct FatScanner<'a> {
    reader: &'a mut dyn BlockReader,
    layout: FatLayout,
    table: FatTable,
    base_offset: u64,
    region_size: u64,
    options: &'a ScanOptions,
    control: &'a dyn ScanControl,
    started: Instant,
    bytes_processed: u64,
    files: Vec<RecoverableFile>,
    next_id: u64,
    visited_dirs: HashSet<u32>,
    cancelled: bool,
}

impl<'a> FatScanner<'a> {
    fn scan_root(&mut self) -> Result<()> {
        if self.layout.kind == FsKind::Fat32 {
            let start = self.layout.root_cluster;
            if let Some(data) = self.read_dir_cluster_chain(start)? {
                self.visited_dirs.insert(start);
                self.scan_directory_data(&data, "/")?;
            }
        } else {
            let data = read_up_to(self.reader, self.layout.root_dir_offset, self.layout.root_dir_bytes as usize)?;
            self.bytes_processed = self.bytes_processed.saturating_add(data.len() as u64);
            self.scan_directory_data(&data, "/")?;
        }
        Ok(())
    }

    fn read_dir_cluster_chain(&mut self, start_cluster: u32) -> Result<Option<Vec<u8>>> {
        let mut data = Vec::new();
        let mut cluster = start_cluster;
        let mut seen = HashSet::new();
        while cluster >= 2 && !self.layout.is_eoc(cluster) && !self.layout.is_bad(cluster) {
            if !seen.insert(cluster) || data.len() >= MAX_DIR_BYTES {
                break;
            }
            let Some(offset) = self.layout.cluster_offset(cluster) else {
                break;
            };
            if offset.saturating_add(self.layout.cluster_size) > self.base_offset.saturating_add(self.region_size) {
                break;
            }
            let chunk = read_up_to(self.reader, offset, self.layout.cluster_size as usize)?;
            self.bytes_processed = self.bytes_processed.saturating_add(chunk.len() as u64);
            let complete = chunk.len() == self.layout.cluster_size as usize;
            data.extend_from_slice(&chunk);
            if !complete {
                break;
            }
            cluster = self.table.entry(self.reader, &self.layout, cluster)?;
            if cluster == 0 {
                break;
            }
        }
        Ok(Some(data))
    }

    fn scan_directory_data(&mut self, data: &[u8], dir_path: &str) -> Result<()> {
        let mut lfn_parts: Vec<Vec<u16>> = Vec::new();
        let mut offset = 0usize;
        while offset + 32 <= data.len() {
            if self.control.is_cancelled() {
                self.cancelled = true;
                return Ok(());
            }
            let entry = &data[offset..offset + 32];
            offset += 32;
            if entry[0] == 0x00 {
                break;
            }
            let attributes = entry[11];
            if attributes & 0x0F == 0x0F {
                let mut part = Vec::with_capacity(13);
                for range in [1..11, 14..26, 28..32] {
                    for pair in entry[range].chunks_exact(2) {
                        let unit = u16::from_le_bytes([pair[0], pair[1]]);
                        if unit != 0x0000 && unit != 0xFFFF {
                            part.push(unit);
                        }
                    }
                }
                lfn_parts.push(part);
                continue;
            }
            let lfn = if lfn_parts.is_empty() {
                None
            } else {
                let mut units = Vec::new();
                for part in lfn_parts.iter().rev() {
                    units.extend_from_slice(part);
                }
                lfn_parts.clear();
                let name = String::from_utf16_lossy(&units).trim_matches('\u{0}').to_string();
                if name.is_empty() { None } else { Some(name) }
            };
            let is_deleted = entry[0] == 0xE5;
            if attributes & 0x08 != 0 {
                continue;
            }
            let is_directory = attributes & 0x10 != 0;
            let short_name = decode_short_name(entry);
            if short_name == "." || short_name == ".." {
                continue;
            }
            let name = lfn.unwrap_or(short_name);
            let cluster = u32::from(u16le(entry, 26).unwrap_or(0))
                | ((u32::from(u16le(entry, 20).unwrap_or(0))) << 16);
            let size = u32le(entry, 28).unwrap_or(0) as u64;

            if is_directory {
                if !is_deleted && cluster >= 2 {
                    if self.visited_dirs.insert(cluster) {
                        let child_path = join_path(dir_path, &name);
                        if let Some(child_data) = self.read_dir_cluster_chain(cluster)? {
                            self.scan_directory_data(&child_data, &child_path)?;
                            if self.cancelled {
                                return Ok(());
                            }
                        }
                    }
                } else if is_deleted && self.options.include_directories {
                    self.push_candidate(
                        &name,
                        dir_path,
                        size,
                        cluster,
                        true,
                        true,
                    )?;
                }
                continue;
            }
            if is_deleted {
                self.push_candidate(&name, dir_path, size, cluster, false, true)?;
            }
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

    fn push_candidate(
        &mut self,
        name: &str,
        dir_path: &str,
        size: u64,
        cluster: u32,
        is_directory: bool,
        deleted: bool,
    ) -> Result<()> {
        let id = format!("f{:06}", self.next_id);
        self.next_id += 1;
        let original_path = Some(join_path(dir_path, name));
        if is_directory {
            let file = build_file(
                id,
                name.to_string(),
                original_path,
                size,
                FileKind::Other,
                Recoverability::Partial,
                deleted,
                Vec::new(),
                None,
            );
            self.files.push(file);
            return Ok(());
        }

        let mut extents = Vec::new();
        if cluster >= 2 && size > 0 {
            let max_clusters = ((size + self.layout.cluster_size - 1) / self.layout.cluster_size)
                .min(self.layout.cluster_count)
                .max(1);
            let mut current = cluster;
            let mut visited = HashSet::new();
            let mut produced = 0u64;
            while current >= 2 && current as u64 <= self.layout.cluster_count + 1 {
                if produced >= max_clusters || !visited.insert(current) || self.layout.is_bad(current) {
                    break;
                }
                let Some(offset) = self.layout.cluster_offset(current) else {
                    break;
                };
                if offset.saturating_add(self.layout.cluster_size)
                    > self.base_offset.saturating_add(self.region_size)
                {
                    break;
                }
                extents.push(FileExtent {
                    offset_bytes: offset,
                    length_bytes: self.layout.cluster_size,
                    sparse: false,
                });
                produced += 1;
                let next = self.table.entry(self.reader, &self.layout, current)?;
                if next == 0 || self.layout.is_eoc(next) || self.layout.is_bad(next) {
                    break;
                }
                current = next;
            }
            extents = normalize_extents(extents, size);
        }

        let available = extents_total(&extents);
        let recoverability = if size == 0 {
            Recoverability::Excellent
        } else if extents.is_empty() {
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

fn decode_short_name(entry: &[u8]) -> String {
    let base_bytes = &entry[0..8];
    let ext_bytes = &entry[8..11];
    let mut base = String::new();
    for (index, byte) in base_bytes.iter().enumerate() {
        if index == 0 && entry[0] == 0xE5 {
            base.push('?');
            continue;
        }
        let value = if index == 0 && *byte == 0x05 { 0xE5 } else { *byte };
        if value == 0 || value == b' ' {
            continue;
        }
        base.push(value as char);
    }
    let mut ext = String::new();
    for byte in ext_bytes {
        if *byte != 0 && *byte != b' ' {
            ext.push(*byte as char);
        }
    }
    if ext.is_empty() { base } else { format!("{base}.{ext}") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::partition::tests::MemoryReader;
    use recoverx_core::cancel::BasicScanControl;
    use recoverx_core::modules::quick_scanner::ScanOptions;

    fn build_fat12_image() -> Vec<u8> {
        let bps = 512usize;
        let total_sectors = 64usize;
        let mut image = vec![0u8; bps * total_sectors];
        image[0] = 0xEB;
        image[1] = 0x3C;
        image[2] = 0x90;
        image[3..11].copy_from_slice(b"MSDOS5.0");
        image[11..13].copy_from_slice(&(bps as u16).to_le_bytes());
        image[13] = 1;
        image[14..16].copy_from_slice(&1u16.to_le_bytes());
        image[16] = 1;
        image[17..19].copy_from_slice(&16u16.to_le_bytes());
        image[19..21].copy_from_slice(&(total_sectors as u16).to_le_bytes());
        image[21] = 0xF8;
        image[22..24].copy_from_slice(&1u16.to_le_bytes());
        image[54..62].copy_from_slice(b"FAT12   ");
        image[510] = 0x55;
        image[511] = 0xAA;
        let fat_offset = 512usize;
        let root_offset = 1024usize;
        let data_offset = root_offset + 16 * 32;
        // FAT entries: 0,1 reserved; cluster 2 EOC, cluster 3 free.
        image[fat_offset] = 0xF8;
        image[fat_offset + 1] = 0xFF;
        image[fat_offset + 2] = 0xFF;
        image[fat_offset + 3] = 0x0F;
        // Root directory entry: deleted file HELLO.TXT, cluster 2, 5 bytes.
        let entry = &mut image[root_offset..root_offset + 32];
        entry[0] = 0xE5;
        entry[1..8].copy_from_slice(b"ELLO   ");
        entry[8..11].copy_from_slice(b"TXT");
        entry[11] = 0x20;
        entry[26..28].copy_from_slice(&2u16.to_le_bytes());
        entry[28..32].copy_from_slice(&5u32.to_le_bytes());
        image[data_offset..data_offset + 5].copy_from_slice(b"hello");
        image
    }

    #[test]
    fn scans_deleted_file_from_fat12_image() {
        let mut reader = MemoryReader { data: build_fat12_image() };
        let control = BasicScanControl::new();
        let options = ScanOptions {
            device_id: "test:fat".into(),
            partition_id: None,
            start_offset_bytes: None,
            length_bytes: None,
            include_directories: false,
        };
        let result = scan_fat(&mut reader, 0, 64 * 512, &options, &control, "scan-test").unwrap();
        assert!(!result.cancelled);
        assert_eq!(result.files.len(), 1);
        let file = &result.files[0];
        assert_eq!(file.size_bytes, 5);
        assert!(file.name.ends_with("ELLO.TXT"));
        assert!(file.deleted);
        assert_eq!(file.recoverability, Recoverability::Good);
        assert_eq!(file.extents.len(), 1);
        let mut buf = vec![0u8; 5];
        reader.read_at(file.extents[0].offset_bytes, &mut buf).unwrap();
        assert_eq!(&buf, b"hello");
    }
}
