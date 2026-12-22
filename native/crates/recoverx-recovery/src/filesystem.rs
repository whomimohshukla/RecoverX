use recoverx_core::device::FileSystemInfo;
use recoverx_core::error::Result;
use recoverx_core::modules::block_reader::BlockReader;
use recoverx_core::modules::filesystem_detector::FileSystemDetector;

use crate::util::{read_up_to, u16le, u32le, u64le};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FsKind {
    Fat12,
    Fat16,
    Fat32,
    Exfat,
    Ntfs,
    Ext2,
    Ext3,
    Ext4,
}

impl FsKind {
    pub fn label(self) -> &'static str {
        match self {
            FsKind::Fat12 => "fat12",
            FsKind::Fat16 => "fat16",
            FsKind::Fat32 => "fat32",
            FsKind::Exfat => "exfat",
            FsKind::Ntfs => "ntfs",
            FsKind::Ext2 => "ext2",
            FsKind::Ext3 => "ext3",
            FsKind::Ext4 => "ext4",
        }
    }
}

#[derive(Debug, Clone)]
pub struct FileSystemDetection {
    pub kind: FsKind,
    pub info: FileSystemInfo,
}

#[derive(Debug, Default, Clone, Copy)]
pub struct OnDiskFileSystemDetector;

impl FileSystemDetector for OnDiskFileSystemDetector {
    fn detect(&self, reader: &mut dyn BlockReader) -> Result<Option<FileSystemInfo>> {
        let size = reader.size_bytes();
        Ok(detect_filesystem_at(reader, 0, size).map(|detection| detection.info))
    }
}

pub fn detect_filesystem_at(
    reader: &mut dyn BlockReader,
    base_offset: u64,
    region_size: u64,
) -> Option<FileSystemDetection> {
    let probe_len = region_size.min(4096) as usize;
    if probe_len < 512 {
        return None;
    }
    let data = read_up_to(reader, base_offset, probe_len).ok()?;
    let slice_end = data.len().min(region_size as usize);
    let data = &data[..slice_end];
    if data.len() < 512 {
        return None;
    }

    // NTFS
    if data.len() >= 512 && &data[3..11] == b"NTFS    " {
        let bytes_per_sector = u16le(data, 11)? as u32;
        let sectors_per_cluster = data[13] as u32;
        if matches!(bytes_per_sector, 512 | 1024 | 2048 | 4096)
            && sectors_per_cluster.is_power_of_two()
            && sectors_per_cluster > 0
        {
            let serial = u64le(data, 72).unwrap_or(0);
            return Some(FileSystemDetection {
                kind: FsKind::Ntfs,
                info: FileSystemInfo::new(
                    "ntfs",
                    None,
                    Some(format!("{serial:016X}")),
                    Vec::new(),
                ),
            });
        }
    }

    // exFAT
    if data.len() >= 512 && &data[3..11] == b"EXFAT   " {
        let bps_shift = data[108] as u32;
        let spc_shift = data[109] as u32;
        if (9..=12).contains(&bps_shift) && spc_shift <= 25 {
            let serial = u32le(data, 100).unwrap_or(0);
            return Some(FileSystemDetection {
                kind: FsKind::Exfat,
                info: FileSystemInfo::new(
                    "exfat",
                    None,
                    Some(format!("{serial:08X}")),
                    Vec::new(),
                ),
            });
        }
    }

    // ext2/3/4
    if data.len() >= 1024 + 104 && u16le(data, 1024 + 56) == Some(0xEF53) {
        let log_block_size = u32le(data, 1024 + 24).unwrap_or(0);
        let blocks = u32le(data, 1024 + 4).unwrap_or(0) as u64
            | ((u32le(data, 1024 + 336).unwrap_or(0) as u64) << 32);
        let inodes = u32le(data, 1024 + 0).unwrap_or(0);
        if log_block_size <= 6 && blocks > 0 && inodes > 0 {
            let incompat = u32le(data, 1024 + 96).unwrap_or(0);
            let compat = u32le(data, 1024 + 92).unwrap_or(0);
            let kind = if incompat & 0x40 != 0
                || incompat & 0x80 != 0
                || incompat & 0x200 != 0
            {
                FsKind::Ext4
            } else if compat & 0x4 != 0 {
                FsKind::Ext3
            } else {
                FsKind::Ext2
            };
            let label_raw = &data[1024 + 120..1024 + 136];
            let label_end = label_raw.iter().position(|b| *b == 0).unwrap_or(16);
            let label = String::from_utf8_lossy(&label_raw[..label_end]).trim().to_string();
            let uuid = &data[1024 + 104..1024 + 120];
            let uuid = format!(
                "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
                uuid[0], uuid[1], uuid[2], uuid[3], uuid[4], uuid[5], uuid[6], uuid[7],
                uuid[8], uuid[9], uuid[10], uuid[11], uuid[12], uuid[13], uuid[14], uuid[15]
            );
            return Some(FileSystemDetection {
                kind,
                info: FileSystemInfo::new(
                    kind.label(),
                    if label.is_empty() { None } else { Some(label) },
                    Some(uuid),
                    Vec::new(),
                ),
            });
        }
    }

    // FAT12/16/32
    if data[0] == 0xEB || data[0] == 0xE9 {
        if let Some(kind) = detect_fat_kind(data.len().min(4096).min(region_size as usize), &data[..data.len().min(4096)]) {
            let boot = &data[..data.len().min(512)];
            let serial = if kind == FsKind::Fat32 {
                u32le(boot, 67).unwrap_or(0)
            } else {
                u32le(boot, 39).unwrap_or(0)
            };
            return Some(FileSystemDetection {
                kind,
                info: FileSystemInfo::new(
                    kind.label(),
                    None,
                    Some(format!("{serial:08X}")),
                    Vec::new(),
                ),
            });
        }
    }
    None
}

pub(crate) fn detect_fat_kind(_total_len: usize, boot: &[u8]) -> Option<FsKind> {
    if boot.len() < 512 {
        return None;
    }
    let bytes_per_sector = u16le(boot, 11)? as u32;
    let sectors_per_cluster = boot[13] as u32;
    let reserved = u16le(boot, 14)? as u32;
    let fats = boot[16] as u32;
    let root_entries = u16le(boot, 17)? as u32;
    let total_sectors_16 = u16le(boot, 19)? as u32;
    let fat_size_16 = u16le(boot, 22)? as u32;
    let total_sectors_32 = u32le(boot, 32).unwrap_or(0);
    let fat_size_32 = u32le(boot, 36).unwrap_or(0);

    if !matches!(bytes_per_sector, 512 | 1024 | 2048 | 4096) {
        return None;
    }
    if sectors_per_cluster == 0
        || !sectors_per_cluster.is_power_of_two()
        || sectors_per_cluster > 128
    {
        return None;
    }
    if reserved == 0 || !(1..=4).contains(&fats) {
        return None;
    }
    let total_sectors = if total_sectors_16 != 0 { total_sectors_16 } else { total_sectors_32 } as u64;
    if total_sectors == 0 {
        return None;
    }
    let fat_size = if fat_size_16 != 0 { fat_size_16 } else { fat_size_32 } as u64;
    if fat_size == 0 {
        return None;
    }
    let root_dir_sectors = ((root_entries as u64 * 32) + bytes_per_sector as u64 - 1) / bytes_per_sector as u64;
    let data_sectors = total_sectors
        .checked_sub(reserved as u64 + fats as u64 * fat_size + root_dir_sectors)?;
    let cluster_count = data_sectors / sectors_per_cluster as u64;
    if cluster_count == 0 || cluster_count > 0x0FFF_FFF0 {
        return None;
    }
    let kind = if cluster_count < 4085 {
        FsKind::Fat12
    } else if cluster_count < 65525 {
        FsKind::Fat16
    } else {
        FsKind::Fat32
    };
    // Reject random MBRs that accidentally satisfy generic arithmetic.
    if kind == FsKind::Fat32 && root_entries != 0 {
        return None;
    }
    if kind != FsKind::Fat32 && !(root_entries > 0 && fat_size_16 != 0) {
        return None;
    }
    if kind == FsKind::Fat32 {
        let root_cluster = u32le(boot, 44).unwrap_or(0);
        if root_cluster < 2 {
            return None;
        }
    }
    // A real FAT boot sector names its type in the extended BPB. Accept a
    // missing string only when the fields are otherwise plausible; most
    // formatters write one of these.
    let declared = if kind == FsKind::Fat32 {
        String::from_utf8_lossy(&boot[82..90]).to_string()
    } else {
        String::from_utf8_lossy(&boot[54..62]).to_string()
    };
    if declared.starts_with("FAT") {
        let expected = match kind {
            FsKind::Fat12 => "FAT12",
            FsKind::Fat16 => "FAT16",
            FsKind::Fat32 => "FAT32",
            _ => "",
        };
        if !declared.starts_with(expected) {
            return None;
        }
    }
    Some(kind)
}
