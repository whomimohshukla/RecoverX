use recoverx_core::error::{RecoverxError, Result};
use recoverx_core::modules::block_reader::BlockReader;
use recoverx_core::modules::partition_scanner::{
    PartitionEntry, PartitionScanner, PartitionScheme, PartitionTable,
};

use crate::util::{read_up_to, u32le, u64le, utf16le_to_string};

const SECTOR: u64 = 512;

#[derive(Debug, Default, Clone, Copy)]
pub struct MbrGptScanner;

impl PartitionScanner for MbrGptScanner {
    fn scan(&self, reader: &mut dyn BlockReader) -> Result<PartitionTable> {
        parse_partition_table(reader, 0)
    }
}

pub fn parse_partition_table(reader: &mut dyn BlockReader, base_offset: u64) -> Result<PartitionTable> {
    let sector = read_up_to(reader, base_offset, 512)?;
    if sector.len() < 512 {
        return Ok(PartitionTable {
            scheme: PartitionScheme::Unknown,
            entries: Vec::new(),
        });
    }
    if sector[510] != 0x55 || sector[511] != 0xAA {
        return Ok(PartitionTable {
            scheme: PartitionScheme::Unknown,
            entries: Vec::new(),
        });
    }

    let mut mbr_entries = Vec::new();
    let mut protective = false;
    for index in 0..4 {
        let offset = 446 + index * 16;
        let type_id = sector[offset + 4];
        if type_id == 0xEE {
            protective = true;
        }
        let lba = u32le(&sector, offset + 8).unwrap_or(0) as u64;
        let sectors = u32le(&sector, offset + 12).unwrap_or(0) as u64;
        if type_id == 0 || sectors == 0 {
            continue;
        }
        mbr_entries.push(PartitionEntry {
            number: index as u32 + 1,
            offset_bytes: base_offset.saturating_add(lba.saturating_mul(SECTOR)),
            size_bytes: sectors.saturating_mul(SECTOR),
            type_id: format!("0x{type_id:02x}"),
            name: None,
        });
    }

    if protective {
        if let Ok(gpt) = parse_gpt(reader, base_offset) {
            if !gpt.entries.is_empty() {
                return Ok(gpt);
            }
        }
    }

    if mbr_entries.is_empty() {
        Ok(PartitionTable {
            scheme: PartitionScheme::Unknown,
            entries: Vec::new(),
        })
    } else {
        Ok(PartitionTable {
            scheme: PartitionScheme::Mbr,
            entries: mbr_entries,
        })
    }
}

pub fn parse_gpt(reader: &mut dyn BlockReader, base_offset: u64) -> Result<PartitionTable> {
    let header = read_up_to(reader, base_offset.saturating_add(SECTOR), 512)?;
    if header.len() < 92 || &header[0..8] != b"EFI PART" {
        return Err(RecoverxError::Protocol("GPT header signature missing".to_string()));
    }
    let entry_lba = u64le(&header, 72).unwrap_or(0);
    let entry_count = u32le(&header, 80).unwrap_or(0).min(4096);
    let entry_size = u32le(&header, 84).unwrap_or(128).clamp(128, 4096) as usize;
    if entry_count == 0 {
        return Ok(PartitionTable {
            scheme: PartitionScheme::Gpt,
            entries: Vec::new(),
        });
    }
    let total_bytes = (entry_count as usize).saturating_mul(entry_size).min(4 * 1024 * 1024);
    let raw = read_up_to(
        reader,
        base_offset.saturating_add(entry_lba.saturating_mul(SECTOR)),
        total_bytes,
    )?;
    let mut entries = Vec::new();
    for index in 0..entry_count as usize {
        let start = index * entry_size;
        let Some(entry) = raw.get(start..start + entry_size) else {
            break;
        };
        if entry[0..16].iter().all(|byte| *byte == 0) {
            continue;
        }
        let type_guid = format_guid(&entry[0..16]);
        let first_lba = u64le(entry, 32).unwrap_or(0);
        let last_lba = u64le(entry, 40).unwrap_or(0);
        if last_lba < first_lba {
            continue;
        }
        let name = if entry.len() >= 128 {
            let name = utf16le_to_string(&entry[56..128]);
            if name.trim().is_empty() { None } else { Some(name.trim().to_string()) }
        } else {
            None
        };
        entries.push(PartitionEntry {
            number: index as u32 + 1,
            offset_bytes: base_offset.saturating_add(first_lba.saturating_mul(SECTOR)),
            size_bytes: (last_lba - first_lba + 1).saturating_mul(SECTOR),
            type_id: type_guid,
            name,
        });
    }
    Ok(PartitionTable {
        scheme: PartitionScheme::Gpt,
        entries,
    })
}

fn format_guid(bytes: &[u8]) -> String {
    if bytes.len() < 16 {
        return String::new();
    }
    let d1 = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    let d2 = u16::from_le_bytes([bytes[4], bytes[5]]);
    let d3 = u16::from_le_bytes([bytes[6], bytes[7]]);
    let rest: String = bytes[8..16].iter().map(|byte| format!("{byte:02x}")).collect();
    format!("{d1:08x}-{d2:04x}-{d3:04x}-{}-{}", &rest[0..4], &rest[4..12])
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use recoverx_core::cancel::BasicScanControl;
    use recoverx_core::error::RecoverxError;
    use recoverx_core::modules::block_reader::BlockReader;

    pub(crate) struct MemoryReader {
        pub data: Vec<u8>,
    }

    impl BlockReader for MemoryReader {
        fn device_id(&self) -> &str { "test:mem" }
        fn device_path(&self) -> &str { "/mem" }
        fn size_bytes(&self) -> u64 { self.data.len() as u64 }
        fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> Result<usize> {
            let start = offset as usize;
            if start >= self.data.len() {
                return Ok(0);
            }
            let available = &self.data[start..];
            let count = available.len().min(buf.len());
            buf[..count].copy_from_slice(&available[..count]);
            Ok(count)
        }
    }

    #[test]
    fn parses_mbr_partitions() {
        let mut disk = vec![0u8; 2 * 1024 * 1024];
        disk[510] = 0x55;
        disk[511] = 0xAA;
        let entry = &mut disk[446..462];
        entry[4] = 0x0C;
        entry[8..12].copy_from_slice(&2048u32.to_le_bytes());
        entry[12..16].copy_from_slice(&4096u32.to_le_bytes());
        let mut reader = MemoryReader { data: disk };
        let table = MbrGptScanner.scan(&mut reader).unwrap();
        assert_eq!(table.scheme, PartitionScheme::Mbr);
        assert_eq!(table.entries.len(), 1);
        assert_eq!(table.entries[0].offset_bytes, 2048 * 512);
        assert_eq!(table.entries[0].size_bytes, 4096 * 512);
        assert_eq!(table.entries[0].type_id, "0x0c");
    }

    #[test]
    fn parses_gpt_partitions() {
        let mut disk = vec![0u8; 1024 * 1024];
        disk[510] = 0x55;
        disk[511] = 0xAA;
        disk[446 + 4] = 0xEE;
        disk[446 + 8..446 + 12].copy_from_slice(&1u32.to_le_bytes());
        disk[446 + 12..446 + 16].copy_from_slice(&2047u32.to_le_bytes());
        let hdr = &mut disk[512..1024];
        hdr[0..8].copy_from_slice(b"EFI PART");
        hdr[72..80].copy_from_slice(&2u64.to_le_bytes());
        hdr[80..84].copy_from_slice(&1u32.to_le_bytes());
        hdr[84..88].copy_from_slice(&128u32.to_le_bytes());
        let part = &mut disk[1024..1152];
        part[0] = 0x11;
        part[32..40].copy_from_slice(&2048u64.to_le_bytes());
        part[40..48].copy_from_slice(&4095u64.to_le_bytes());
        for (i, unit) in "Data".encode_utf16().enumerate() {
            part[56 + i * 2..58 + i * 2].copy_from_slice(&unit.to_le_bytes());
        }
        let mut reader = MemoryReader { data: disk };
        let table = MbrGptScanner.scan(&mut reader).unwrap();
        assert_eq!(table.scheme, PartitionScheme::Gpt);
        assert_eq!(table.entries.len(), 1);
        assert_eq!(table.entries[0].offset_bytes, 2048 * 512);
        assert_eq!(table.entries[0].name.as_deref(), Some("Data"));
    }

    #[test]
    fn unknown_table_is_not_an_error() {
        let mut reader = MemoryReader { data: vec![0u8; 4096] };
        let table = MbrGptScanner.scan(&mut reader).unwrap();
        assert_eq!(table.scheme, PartitionScheme::Unknown);
        assert!(table.entries.is_empty());
        let _ = BasicScanControl::new();
        let _: Option<RecoverxError> = None;
    }
}
