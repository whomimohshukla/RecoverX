//! Integration tests against disposable filesystem images created with
//! standard host tools. Tests skip cleanly when a formatting tool is not
//! installed; no physical device is ever touched.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use recoverx_core::cancel::BasicScanControl;
use recoverx_core::error::{RecoverxError, Result};
use recoverx_core::modules::block_reader::BlockReader;
use recoverx_core::modules::quick_scanner::{QuickScanner, ScanOptions};
use recoverx_recovery::QuickScannerImpl;

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct MemoryReader {
    data: Vec<u8>,
}

impl MemoryReader {
    fn from_image(path: &Path) -> Self {
        Self {
            data: fs::read(path).expect("read disposable test image"),
        }
    }

    fn bytes(&self, file: &recoverx_core::modules::quick_scanner::RecoverableFile) -> Vec<u8> {
        let mut out = Vec::new();
        if let Some(inline) = &file.inline_data {
            out.extend_from_slice(inline);
            return out;
        }
        for extent in &file.extents {
            if extent.sparse {
                out.extend(std::iter::repeat(0u8).take(extent.length_bytes as usize));
                continue;
            }
            let start = extent.offset_bytes as usize;
            let end = start + extent.length_bytes as usize;
            if end <= self.data.len() {
                out.extend_from_slice(&self.data[start..end]);
            }
        }
        out.truncate(file.size_bytes as usize);
        out
    }
}

impl BlockReader for MemoryReader {
    fn device_id(&self) -> &str {
        "test:image"
    }

    fn device_path(&self) -> &str {
        "memory://image"
    }

    fn size_bytes(&self) -> u64 {
        self.data.len() as u64
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> Result<usize> {
        let offset = offset as usize;
        if offset >= self.data.len() {
            return Ok(0);
        }
        let available = (self.data.len() - offset).min(buf.len());
        buf[..available].copy_from_slice(&self.data[offset..offset + available]);
        Ok(available)
    }
}

fn temp_dir(label: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "recoverx-recovery-it-{label}-{}-{n}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn tool_exists(tool: &str) -> bool {
    Command::new("sh")
        .arg("-c")
        .arg(format!("command -v {tool} >/dev/null 2>&1"))
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

fn run_tool(tool: &str, args: &[&str]) -> bool {
    if !tool_exists(tool) {
        eprintln!("skipping test: required tool '{tool}' is not installed");
        return false;
    }
    let output = Command::new(tool).args(args).output().expect("spawn tool");
    assert!(
        output.status.success(),
        "{tool} {args:?} failed: {}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    true
}

fn scan(image_path: &Path) -> (recoverx_core::modules::quick_scanner::ScanResult, MemoryReader) {
    let mut reader = MemoryReader::from_image(image_path);
    let control = BasicScanControl::new();
    let options = ScanOptions {
        device_id: "test:image".into(),
        partition_id: None,
        start_offset_bytes: None,
        length_bytes: None,
        include_directories: false,
    };
    let result = QuickScannerImpl
        .scan(&mut reader, &options, &control)
        .expect("scan generated image");
    (result, reader)
}

#[test]
fn scans_real_ext4_image_and_reads_deleted_inode() {
    let dir = temp_dir("ext4");
    let payload_path = dir.join("payload.bin");
    let payload: Vec<u8> = (0..9000u32).map(|value| (value % 251) as u8).collect();
    fs::write(&payload_path, &payload).unwrap();
    let image = dir.join("ext4.img");

    let file = fs::File::create(&image).unwrap();
    file.set_len(32 * 1024 * 1024).unwrap();
    drop(file);
    if !run_tool("mkfs.ext4", &["-q", "-F", "-b", "1024", image.to_str().unwrap()]) {
        fs::remove_dir_all(&dir).ok();
        return;
    }
    assert!(run_tool(
        "debugfs",
        &[
            "-w",
            "-R",
            &format!("write {} hello.bin", payload_path.display()),
            image.to_str().unwrap()
        ]
    ));
    assert!(run_tool(
        "debugfs",
        &["-w", "-R", "rm hello.bin", image.to_str().unwrap()]
    ));

    let (result, reader) = scan(&image);
    assert!(!result.cancelled);
    assert!(result.bytes_scanned > 0);
    let recovered = result
        .files
        .iter()
        .find(|candidate| candidate.size_bytes == payload.len() as u64)
        .unwrap_or_else(|| panic!("deleted ext4 inode not found: {:?}", result.files));
    assert!(recovered.deleted);
    assert_ne!(recovered.recoverability, recoverx_core::modules::quick_scanner::Recoverability::Overwritten);
    assert_eq!(reader.bytes(recovered), payload);
    fs::remove_dir_all(&dir).ok();
}

fn patch_ntfs_deleted_in_use_flag(image: &Path, name: &str) {
    let mut data = fs::read(image).unwrap();
    let bytes_per_sector = u16::from_le_bytes([data[11], data[12]]) as usize;
    let sectors_per_cluster = data[13] as usize;
    let cluster_size = bytes_per_sector * sectors_per_cluster;
    let mft_lcn = u64::from_le_bytes(data[48..56].try_into().unwrap()) as usize;
    let raw_record = data[64] as i8;
    let record_size = if raw_record < 0 {
        1usize << (-raw_record as u32)
    } else {
        raw_record as usize * cluster_size
    };
    let mft_offset = mft_lcn * cluster_size;
    let needle: Vec<u8> = name.bytes().flat_map(|byte| [byte, 0]).collect();
    let haystack = &data[mft_offset..];
    let position = haystack
        .windows(needle.len())
        .position(|window| window == needle.as_slice())
        .expect("file name not present in MFT");
    let record_index = position / record_size;
    let record_start = mft_offset + record_index * record_size;
    assert_eq!(&data[record_start..record_start + 4], b"FILE");
    // Clear only the in-use bit; all fixup and attribute bytes stay intact so
    // this simulates the metadata state of a recently deleted MFT record.
    data[record_start + 22] &= !0x01;
    fs::write(image, data).unwrap();
}

#[test]
fn scans_real_ntfs_image_and_reads_deleted_record() {
    let dir = temp_dir("ntfs");
    let payload_path = dir.join("payload.txt");
    let payload = b"RecoverX NTFS deleted-file payload 0123456789\n".repeat(120);
    fs::write(&payload_path, &payload).unwrap();
    let image = dir.join("ntfs.img");

    let file = fs::File::create(&image).unwrap();
    file.set_len(32 * 1024 * 1024).unwrap();
    drop(file);
    if !run_tool("mkfs.ntfs", &["-F", "-Q", "-L", "RXNTFS", image.to_str().unwrap()]) {
        fs::remove_dir_all(&dir).ok();
        return;
    }
    if !run_tool(
        "ntfscp",
        &["-f", image.to_str().unwrap(), payload_path.to_str().unwrap(), "hello.txt"],
    ) {
        fs::remove_dir_all(&dir).ok();
        return;
    }
    patch_ntfs_deleted_in_use_flag(&image, "hello.txt");

    let (result, reader) = scan(&image);
    assert!(!result.cancelled);
    let recovered = result
        .files
        .iter()
        .find(|candidate| candidate.name == "hello.txt")
        .unwrap_or_else(|| panic!("deleted NTFS record not found: {:?}", result.files));
    assert!(recovered.deleted);
    assert!(recovered.original_path.as_deref().unwrap_or("").ends_with("hello.txt"));
    assert_eq!(recovered.size_bytes, payload.len() as u64);
    assert_eq!(reader.bytes(recovered), payload);
    fs::remove_dir_all(&dir).ok();
}

fn patch_vfat_deleted_root_entry(image: &Path, name_8_3: &[u8; 11], payload: &[u8]) {
    let mut data = fs::read(image).unwrap();
    let bps = u16::from_le_bytes([data[11], data[12]]) as usize;
    let spc = data[13] as usize;
    let cluster_size = bps * spc;
    let reserved = u16::from_le_bytes([data[14], data[15]]) as usize;
    let num_fats = data[16] as usize;
    let root_entries = u16::from_le_bytes([data[17], data[18]]) as usize;
    let fat_size_16 = u16::from_le_bytes([data[22], data[23]]) as usize;
    let fat_size_32 = u32::from_le_bytes([data[36], data[37], data[38], data[39]]) as usize;
    let fat_size = if fat_size_16 != 0 { fat_size_16 } else { fat_size_32 };
    let root_entries_sectors = (root_entries * 32 + bps - 1) / bps;
    let root_dir_offset = (reserved + num_fats * fat_size) * bps;
    let root_dir_bytes = root_entries_sectors * bps;
    let data_offset = root_dir_offset + root_dir_bytes;
    let fat_offset = reserved * bps;

    // Mark cluster 2 as EOC in every FAT copy and write the payload there.
    let mut fat_bytes = vec![0u8; fat_size * bps];
    fat_bytes[0] = 0xF8;
    fat_bytes[1] = 0xFF;
    fat_bytes[2] = 0xFF;
    fat_bytes[3] = 0xFF;
    for fat_index in 0..num_fats {
        let offset = fat_offset + fat_index * fat_size * bps;
        data[offset..offset + 4].copy_from_slice(&fat_bytes[..4]);
    }
    let clusters = (payload.len() + cluster_size - 1) / cluster_size;
    assert!(clusters <= 1, "test payload must fit one cluster");

    // For FAT32 the root directory itself occupies cluster 2, so the file data
    // goes into cluster 3; FAT12/FAT16 use cluster 2 for data.
    let (root_cluster, file_cluster) = if root_entries == 0 {
        let root = u32::from_le_bytes([data[44], data[45], data[46], data[47]]) as usize;
        (root, root + 1)
    } else {
        (0, 2)
    };
    let payload_offset = data_offset + (file_cluster - 2) * cluster_size;
    data[payload_offset..payload_offset + payload.len()].copy_from_slice(payload);
    let entry_offset = if root_entries == 0 {
        data_offset + (root_cluster - 2) * cluster_size
    } else {
        root_dir_offset
    };
    let entry = &mut data[entry_offset..entry_offset + 32];
    entry.fill(0);
    entry[0] = 0xE5;
    entry[1..11].copy_from_slice(&name_8_3[1..11]);
    entry[11] = 0x20;
    entry[20..22].copy_from_slice(&((file_cluster >> 16) as u16).to_le_bytes());
    entry[26..28].copy_from_slice(&(file_cluster as u16).to_le_bytes());
    entry[28..32].copy_from_slice(&(payload.len() as u32).to_le_bytes());
    fs::write(image, data).unwrap();
}

#[test]
fn scans_real_fat16_and_fat32_images() {
    for (label, fat_bits) in [("fat16", "16"), ("fat32", "32")] {
        let dir = temp_dir(label);
        let image = dir.join(format!("{label}.img"));
        let size_mb = if fat_bits == "32" { 64 } else { 16 };
        let file = fs::File::create(&image).unwrap();
        file.set_len(size_mb * 1024 * 1024).unwrap();
        drop(file);
        let mut full = vec!["-F", fat_bits];
        full.push(image.to_str().unwrap());
        if !run_tool("mkfs.vfat", &full) {
            fs::remove_dir_all(&dir).ok();
            return;
        }
        let payload = b"fat test payload";
        let name = *b"HELLO   TXT";
        patch_vfat_deleted_root_entry(&image, &name, payload);

        let (result, reader) = scan(&image);
        assert!(!result.cancelled, "{label}");
        let recovered = result
            .files
            .iter()
            .find(|candidate| candidate.size_bytes == payload.len() as u64)
            .unwrap_or_else(|| panic!("deleted FAT file not found in {label}: {:?}", result.files));
        assert!(recovered.deleted, "{label}");
        assert_eq!(reader.bytes(recovered), payload, "{label}");
        fs::remove_dir_all(&dir).ok();
    }
}

#[test]
fn scans_synthetic_exfat_image() {
    let payload = b"exfat deleted payload";
    let mut image = vec![0u8; 64 * 1024];
    image[3..11].copy_from_slice(b"EXFAT   ");
    image[80..84].copy_from_slice(&24u32.to_le_bytes()); // FAT offset sectors
    image[88..92].copy_from_slice(&32u32.to_le_bytes()); // cluster heap offset sectors
    image[92..96].copy_from_slice(&8u32.to_le_bytes()); // cluster count
    image[96..100].copy_from_slice(&2u32.to_le_bytes()); // root cluster
    image[100..104].copy_from_slice(&0x1234_5678u32.to_le_bytes());
    image[108] = 9; // 512-byte sectors
    image[109] = 0; // 1 sector per cluster
    // FAT: root cluster 2 and data cluster 3 are EOC.
    let fat_offset = 24 * 512usize;
    for cluster in [2usize, 3usize] {
        image[fat_offset + cluster * 4..fat_offset + cluster * 4 + 4]
            .copy_from_slice(&0xFFFF_FFF8u32.to_le_bytes());
    }
    let heap_offset = 32 * 512usize;
    let root_offset = heap_offset;
    // Allocation bitmap entry at cluster 4.
    let bitmap_entry = &mut image[root_offset..root_offset + 32];
    bitmap_entry[0] = 0x81;
    bitmap_entry[20..24].copy_from_slice(&4u32.to_le_bytes());
    bitmap_entry[24..32].copy_from_slice(&2u64.to_le_bytes());
    // Deleted file directory entry set at offset 32.
    let set_offset = root_offset + 32;
    image[set_offset] = 0x05;
    image[set_offset + 1] = 2; // two secondary entries
    image[set_offset + 4] = 0x20; // archive attribute
    let stream = &mut image[set_offset + 32..set_offset + 64];
    stream[0] = 0x40;
    stream[1] = 0x02; // NoFatChain: data is contiguous
    stream[3] = 9; // name length
    stream[20..24].copy_from_slice(&3u32.to_le_bytes());
    stream[24..32].copy_from_slice(&(payload.len() as u64).to_le_bytes());
    let name = &mut image[set_offset + 64..set_offset + 96];
    name[0] = 0x41;
    for (index, unit) in "HELLO.TXT".encode_utf16().enumerate() {
        name[2 + index * 2..2 + index * 2 + 2].copy_from_slice(&unit.to_le_bytes());
    }
    let payload_offset = heap_offset + (3 - 2) * 512;
    image[payload_offset..payload_offset + payload.len()].copy_from_slice(payload);

    let mut reader = MemoryReader { data: image };
    let options = ScanOptions {
        device_id: "test:exfat".into(),
        partition_id: None,
        start_offset_bytes: None,
        length_bytes: None,
        include_directories: false,
    };
    let result = QuickScannerImpl
        .scan(&mut reader, &options, &BasicScanControl::new())
        .expect("scan exfat image");
    assert_eq!(result.files.len(), 1, "{:?}", result.files);
    let file = &result.files[0];
    assert_eq!(file.name, "HELLO.TXT");
    assert!(file.deleted);
    assert_eq!(reader.bytes(file), payload);
}

#[test]
fn malformed_and_zero_images_never_panic() {
    for len in [0usize, 1, 511, 512, 4096, 1_048_576] {
        let mut reader = MemoryReader { data: vec![0u8; len] };
        let control = BasicScanControl::new();
        let options = ScanOptions {
            device_id: "test:zero".into(),
            partition_id: None,
            start_offset_bytes: None,
            length_bytes: None,
            include_directories: false,
        };
        let result = QuickScannerImpl.scan(&mut reader, &options, &control);
        assert!(
            matches!(result, Err(RecoverxError::InvalidArgument(_))),
            "zero image of {len} bytes must be rejected cleanly"
        );
    }
    // A truncated ext superblock (magic present, rest cut short) must return a
    // structured error rather than panic.
    let mut truncated_ext = MemoryReader {
        data: vec![0u8; 2048],
    };
    truncated_ext.data[1080] = 0x53;
    truncated_ext.data[1081] = 0xEF;
    let options = ScanOptions {
        device_id: "test:trunc".into(),
        partition_id: None,
        start_offset_bytes: None,
        length_bytes: None,
        include_directories: false,
    };
    let result = QuickScannerImpl.scan(&mut truncated_ext, &options, &BasicScanControl::new());
    assert!(result.is_err());
}
