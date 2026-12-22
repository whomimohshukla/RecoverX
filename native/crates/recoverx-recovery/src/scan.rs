use recoverx_core::cancel::ScanControl;
use recoverx_core::error::{RecoverxError, Result};
use recoverx_core::modules::block_reader::BlockReader;
use recoverx_core::modules::deep_scanner::DeepScanner;
use recoverx_core::modules::partition_scanner::PartitionScanner;
use recoverx_core::modules::quick_scanner::{
    FileKind, FileExtent, RecoverableFile, ScanOptions, ScanResult, ScanStage,
};
use recoverx_core::modules::quick_scanner::QuickScanner;
use recoverx_core::modules::signature_scanner::{CarvingMode, SignatureScanOptions};
use std::time::Instant;

use crate::exfat::scan_exfat;
use crate::ext::scan_ext;
use crate::fat::scan_fat;
use crate::filesystem::{detect_filesystem_at, FsKind};
use crate::ntfs::scan_ntfs;
use crate::partition::MbrGptScanner;
use crate::util::{elapsed_ms, report_progress};

#[derive(Debug, Default, Clone, Copy)]
pub struct QuickScannerImpl;

#[derive(Debug, Default, Clone, Copy)]
pub struct DeepScannerImpl;

impl QuickScanner for QuickScannerImpl {
    fn scan(
        &self,
        reader: &mut dyn BlockReader,
        options: &ScanOptions,
        control: &dyn ScanControl,
    ) -> Result<ScanResult> {
        let started = Instant::now();
        let base = options.start_offset_bytes.unwrap_or(0);
        let available = reader.size_bytes().saturating_sub(base);
        let region_size = options.length_bytes.unwrap_or(available).min(available);
        let scan_id = options
            .partition_id
            .clone()
            .map(|id| format!("scan-{id}"))
            .unwrap_or_else(crate::util::unique_scan_id);

        let mut files = Vec::new();
        let mut merged_bytes = 0u64;
        let mut cancelled = false;
        let mut scanned_any = false;

        if detect_filesystem_at(reader, base, region_size).is_some() {
            scanned_any = true;
            if let Some(result) = dispatch_metadata_scan(
                reader,
                base,
                region_size,
                options,
                control,
                &scan_id,
            )? {
                merged_bytes = merged_bytes.saturating_add(result.bytes_scanned);
                cancelled |= result.cancelled;
                files.extend(result.files);
            }
        } else if base == 0 {
            // Whole-disk targets may contain a partition table. Scan each
            // supported partition using its real on-disk offset.
            let table = MbrGptScanner.scan(reader)?;
            for partition in &table.entries {
                if control.is_cancelled() {
                    cancelled = true;
                    break;
                }
                if partition.size_bytes == 0 || partition.offset_bytes >= reader.size_bytes() {
                    continue;
                }
                let part_size = partition
                    .size_bytes
                    .min(reader.size_bytes().saturating_sub(partition.offset_bytes));
                if detect_filesystem_at(reader, partition.offset_bytes, part_size).is_none() {
                    continue;
                }
                scanned_any = true;
                let part_options = ScanOptions {
                    device_id: options.device_id.clone(),
                    partition_id: Some(format!("partition-{}", partition.number)),
                    start_offset_bytes: Some(partition.offset_bytes),
                    length_bytes: Some(part_size),
                    include_directories: options.include_directories,
                };
                let part_id = format!("{scan_id}-p{}", partition.number);
                if let Some(result) = dispatch_metadata_scan(
                    reader,
                    partition.offset_bytes,
                    part_size,
                    &part_options,
                    control,
                    &part_id,
                )? {
                    merged_bytes = merged_bytes.saturating_add(result.bytes_scanned);
                    cancelled |= result.cancelled;
                    files.extend(result.files);
                }
            }
        }

        if !scanned_any {
            return Err(RecoverxError::InvalidArgument(
                "No supported filesystem was detected on the selected target. Use Signature Scan for raw or severely damaged media."
                    .to_string(),
            ));
        }

        renumber_files(&mut files);
        report_progress(
            control,
            started,
            if cancelled { ScanStage::Cancelled } else { ScanStage::Completed },
            merged_bytes,
            region_size,
            files.len() as u64,
        );
        Ok(ScanResult {
            scan_id,
            device_id: options.device_id.clone(),
            files,
            cancelled,
            bytes_scanned: merged_bytes,
            elapsed_ms: elapsed_ms(started),
        })
    }
}

impl DeepScanner for DeepScannerImpl {
    fn scan(
        &self,
        reader: &mut dyn BlockReader,
        options: &ScanOptions,
        control: &dyn ScanControl,
    ) -> Result<ScanResult> {
        let started = Instant::now();
        let base = options.start_offset_bytes.unwrap_or(0);
        let available = reader.size_bytes().saturating_sub(base);
        let region_size = options.length_bytes.unwrap_or(available).min(available);
        let scan_id = crate::util::unique_scan_id();
        let mut files: Vec<RecoverableFile> = Vec::new();
        let mut bytes_scanned = 0u64;
        let mut cancelled = false;

        // Exhaustive metadata scan first (same parsers, including orphaned
        // inode/MFT records). Errors here are non-fatal because deep scan also
        // performs magic-number carving on raw/damaged media.
        match QuickScannerImpl.scan(reader, options, control) {
            Ok(result) => {
                bytes_scanned = bytes_scanned.saturating_add(result.bytes_scanned);
                cancelled |= result.cancelled;
                files.extend(result.files);
            }
            Err(RecoverxError::InvalidArgument(_)) => {}
            Err(error) => return Err(error),
        }
        if control.is_cancelled() {
            cancelled = true;
        }

        if !cancelled {
            let carve_options = SignatureScanOptions {
                scan: ScanOptions {
                    device_id: options.device_id.clone(),
                    partition_id: options.partition_id.clone(),
                    start_offset_bytes: Some(base),
                    length_bytes: Some(region_size),
                    include_directories: options.include_directories,
                },
                mode: CarvingMode::Validated,
                max_file_size_bytes: Some(512 * 1024 * 1024),
            };
            if let Ok(outcome) = crate::carver::carve_detailed(reader, &carve_options, control) {
                bytes_scanned = bytes_scanned.saturating_add(outcome.bytes_scanned);
                cancelled |= outcome.cancelled;
                let existing_offsets: std::collections::HashSet<u64> = files
                    .iter()
                    .filter_map(|file| file.extents.first().map(|extent| extent.offset_bytes))
                    .collect();
                for carved_file in outcome.files {
                    let start = carved_file.file.extents.first().map(|extent| extent.offset_bytes);
                    if let Some(start) = start {
                        if existing_offsets.contains(&start) {
                            continue;
                        }
                    }
                    files.push(carved_file.file);
                }
                cancelled |= control.is_cancelled();
            }
            if files.is_empty() {
                report_progress(control, started, ScanStage::Completed, region_size, region_size, 0);
            }
        }

        renumber_files(&mut files);
        Ok(ScanResult {
            scan_id,
            device_id: options.device_id.clone(),
            files,
            cancelled,
            bytes_scanned,
            elapsed_ms: elapsed_ms(started),
        })
    }
}

fn dispatch_metadata_scan(
    reader: &mut dyn BlockReader,
    base: u64,
    region_size: u64,
    options: &ScanOptions,
    control: &dyn ScanControl,
    scan_id: &str,
) -> Result<Option<ScanResult>> {
    let Some(detection) = detect_filesystem_at(reader, base, region_size) else {
        return Ok(None);
    };
    let result = match detection.kind {
        FsKind::Fat12 | FsKind::Fat16 | FsKind::Fat32 => {
            scan_fat(reader, base, region_size, options, control, scan_id)?
        }
        FsKind::Exfat => scan_exfat(reader, base, region_size, options, control, scan_id)?,
        FsKind::Ntfs => scan_ntfs(reader, base, region_size, options, control, scan_id)?,
        FsKind::Ext2 | FsKind::Ext3 | FsKind::Ext4 => {
            scan_ext(reader, base, region_size, options, control, scan_id)?
        }
    };
    Ok(Some(result))
}

fn renumber_files(files: &mut [RecoverableFile]) {
    for (index, file) in files.iter_mut().enumerate() {
        file.id = format!("f{:06}", index);
    }
}

// Keep unused imports visible to the compiler contract checks.
#[allow(dead_code)]
fn _type_checks() {
    let _ = FileKind::Other;
    let _: Option<FileExtent> = None;
}
