use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use recoverx_core::cancel::{BasicScanControl, ScanControl};
use recoverx_core::error::{RecoverxError, Result};
use recoverx_core::modules::block_reader::BlockReader;
use recoverx_core::modules::quick_scanner::{RecoverableFile, ScanProgress, ScanStage};
use recoverx_core::modules::recovery_exporter::{
    RecoveryExporter, RecoveryItemReport, RecoveryOptions, RecoveryReport,
};
use sha2::{Digest, Sha256};

const COPY_CHUNK: usize = 1024 * 1024;

#[derive(Debug, Default, Clone, Copy)]
pub struct SafeRecoveryExporter;

impl SafeRecoveryExporter {
    /// Export with measured progress and cooperative cancellation. Returns
    /// `Cancelled` (leaving no partial temp files) when cancelled between files.
    pub fn export_with_control(
        &self,
        reader: &mut dyn BlockReader,
        files: &[RecoverableFile],
        options: &RecoveryOptions,
        control: &dyn ScanControl,
    ) -> Result<RecoveryReport> {
        let metadata = fs::metadata(&options.destination).map_err(|error| {
            RecoverxError::DestinationRejected(format!(
                "Destination '{}' cannot be accessed: {error}",
                options.destination.display()
            ))
        })?;
        if !metadata.is_dir() {
            return Err(RecoverxError::DestinationRejected(format!(
                "Destination '{}' is not a directory",
                options.destination.display()
            )));
        }
        let root = fs::canonicalize(&options.destination).map_err(|error| {
            RecoverxError::DestinationRejected(format!(
                "Destination '{}' could not be resolved: {error}",
                options.destination.display()
            ))
        })?;

        let started = std::time::Instant::now();
        let total_bytes: u64 = files
            .iter()
            .fold(0u64, |total, file| total.saturating_add(file.size_bytes));
        let mut bytes_processed = 0u64;
        control.report_progress(ScanProgress {
            stage: ScanStage::Exporting,
            bytes_processed: 0,
            total_bytes,
            files_found: 0,
            elapsed_ms: elapsed_ms(started),
        });

        let mut items = Vec::with_capacity(files.len());
        let mut recovered = 0u64;
        let mut failed = 0u64;

        for (index, file) in files.iter().enumerate() {
            if control.is_cancelled() {
                return Err(RecoverxError::Cancelled(
                    "Recovery export was cancelled; completed files were verified and no partial temp file was kept"
                        .to_string(),
                ));
            }
            let mut item = match export_one(reader, file, &root, options) {
                Ok(item) => item,
                Err(error) => RecoveryItemReport {
                    file_id: file.id.clone(),
                    destination: root.clone(),
                    bytes_written: 0,
                    verified_sha256: None,
                    success: false,
                    error: Some(error.to_string()),
                },
            };
            if item.success && item.bytes_written < file.size_bytes && file.size_bytes > 0 {
                let note = format!(
                    "Partial recovery: {} of {} bytes were addressable",
                    item.bytes_written, file.size_bytes
                );
                item.error = Some(match item.error {
                    Some(existing) => format!("{existing}; {note}"),
                    None => note,
                });
            }
            if item.success {
                recovered += 1;
                bytes_processed = bytes_processed.saturating_add(item.bytes_written);
            } else {
                failed += 1;
            }
            items.push(item);
            control.report_progress(ScanProgress {
                stage: ScanStage::Exporting,
                bytes_processed: bytes_processed.min(total_bytes),
                total_bytes,
                files_found: (index + 1) as u64,
                elapsed_ms: elapsed_ms(started),
            });
        }

        Ok(RecoveryReport {
            destination: root,
            requested: files.len() as u64,
            recovered,
            failed,
            items,
        })
    }
}

impl RecoveryExporter for SafeRecoveryExporter {
    fn export(
        &self,
        reader: &mut dyn BlockReader,
        files: &[RecoverableFile],
        options: &RecoveryOptions,
    ) -> Result<RecoveryReport> {
        let control = BasicScanControl::new();
        self.export_with_control(reader, files, options, &control)
    }
}

fn elapsed_ms(started: std::time::Instant) -> u64 {
    started.elapsed().as_millis().min(u64::MAX as u128) as u64
}

fn export_one(
    reader: &mut dyn BlockReader,
    file: &RecoverableFile,
    root: &Path,
    options: &RecoveryOptions,
) -> Result<RecoveryItemReport> {
    let relative = relative_destination(file, options.preserve_directory_structure);
    let target = root.join(&relative);
    if !target.starts_with(root) {
        return Err(RecoverxError::DestinationRejected(
            "Recovered path escaped the destination directory".to_string(),
        ));
    }
    if target.exists() && !options.overwrite_existing {
        return Err(RecoverxError::DestinationRejected(format!(
            "Destination file '{}' already exists",
            target.display()
        )));
    }
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|error| {
            RecoverxError::io(format!("could not create directory '{}'", parent.display()), error)
        })?;
    }

    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    let file_name = target
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "recovered".to_string());
    let temp_path = target
        .parent()
        .unwrap_or(root)
        .join(format!(".{file_name}.recoverx-part-{}-{nonce}", std::process::id()));
    let write_result = (|| -> Result<u64> {
        let mut output = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_path)
            .map_err(|error| {
                RecoverxError::io(
                    format!("could not create '{}'", temp_path.display()),
                    error,
                )
            })?;
        let mut hasher = Sha256::new();
        let written = write_payload(reader, file, &mut output, &mut hasher)?;
        output.sync_all().map_err(|error| {
            RecoverxError::io(format!("could not flush '{}'", temp_path.display()), error)
        })?;
        drop(output);
        let expected_hash = hex(&hasher.finalize());
        let actual_hash = sha256_file(&temp_path)?;
        if actual_hash != expected_hash {
            return Err(RecoverxError::io(
                format!("verification hash mismatch for '{}'", target.display()),
                std::io::Error::new(std::io::ErrorKind::InvalidData, "hash mismatch"),
            ));
        }
        if target.exists() {
            if !options.overwrite_existing {
                return Err(RecoverxError::DestinationRejected(format!(
                    "Destination file '{}' already exists",
                    target.display()
                )));
            }
            fs::remove_file(&target).map_err(|error| {
                RecoverxError::io(format!("could not replace '{}'", target.display()), error)
            })?;
        }
        fs::rename(&temp_path, &target).map_err(|error| {
            RecoverxError::io(
                format!("could not finalize recovered file '{}'", target.display()),
                error,
            )
        })?;
        Ok(written)
    })();

    match write_result {
        Ok(bytes_written) => {
            let hash = sha256_file(&target)?;
            Ok(RecoveryItemReport {
                file_id: file.id.clone(),
                destination: target,
                bytes_written,
                verified_sha256: Some(hash),
                success: true,
                error: None,
            })
        }
        Err(error) => {
            let _ = fs::remove_file(&temp_path);
            Err(error)
        }
    }
}

fn relative_destination(file: &RecoverableFile, preserve: bool) -> PathBuf {
    let mut parts = Vec::new();
    if preserve {
        if let Some(original) = &file.original_path {
            for segment in original.split(['/', '\\']) {
                if segment.is_empty() || segment == "." || segment == ".." {
                    continue;
                }
                parts.push(sanitize_component(segment));
            }
        }
    }
    if parts.is_empty() {
        parts.push(sanitize_component(&file.name));
    }
    let mut path = PathBuf::new();
    for part in parts {
        path.push(part);
    }
    path
}

fn sanitize_component(segment: &str) -> String {
    let cleaned: String = segment
        .chars()
        .map(|ch| {
            if ch == '/' || ch == '\\' || ch == '\0' || ch == ':' || ch == '<' || ch == '>'
                || ch == '"' || ch == '|' || ch == '?' || ch == '*' || ch.is_control()
            {
                '_'
            } else {
                ch
            }
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.').to_string();
    if trimmed.is_empty() {
        "recovered".to_string()
    } else {
        trimmed
    }
}

fn write_payload(
    reader: &mut dyn BlockReader,
    file: &RecoverableFile,
    output: &mut File,
    hasher: &mut Sha256,
) -> Result<u64> {
    if let Some(inline) = &file.inline_data {
        output.write_all(inline).map_err(|error| {
            RecoverxError::io(format!("failed writing '{}'", file.name), error)
        })?;
        hasher.update(inline);
        return Ok(inline.len() as u64);
    }
    if file.extents.is_empty() {
        if file.size_bytes == 0 {
            return Ok(0);
        }
        return Err(RecoverxError::DestinationRejected(format!(
            "No recoverable data extents remain for '{}'",
            file.name
        )));
    }
    let mut written = 0u64;
    let mut remaining = file.size_bytes;
    let mut buffer = vec![0u8; COPY_CHUNK];
    for extent in &file.extents {
        if remaining == 0 {
            break;
        }
        let mut extent_remaining = extent.length_bytes.min(remaining);
        if extent.sparse {
            while extent_remaining > 0 {
                let take = extent_remaining.min(COPY_CHUNK as u64) as usize;
                let zeros = vec![0u8; take];
                output.write_all(&zeros).map_err(|error| {
                    RecoverxError::io(format!("failed writing '{}'", file.name), error)
                })?;
                hasher.update(&zeros);
                written += take as u64;
                extent_remaining -= take as u64;
                remaining -= take as u64;
            }
            continue;
        }
        let mut source_offset = extent.offset_bytes;
        while extent_remaining > 0 {
            let take = extent_remaining.min(COPY_CHUNK as u64) as usize;
            let read = reader.read_at(source_offset, &mut buffer[..take])?;
            if read == 0 {
                return Err(RecoverxError::DeviceDisconnected {
                    offset: source_offset,
                    message: format!("source ended while reading '{}'", file.name),
                });
            }
            output.write_all(&buffer[..read]).map_err(|error| {
                RecoverxError::io(format!("failed writing '{}'", file.name), error)
            })?;
            hasher.update(&buffer[..read]);
            written += read as u64;
            source_offset = source_offset.saturating_add(read as u64);
            extent_remaining -= read as u64;
            remaining = remaining.saturating_sub(read as u64);
        }
    }
    Ok(written)
}

fn sha256_file(path: &Path) -> Result<String> {
    let mut file = File::open(path).map_err(|error| {
        RecoverxError::io(format!("could not reopen '{}' for verification", path.display()), error)
    })?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; COPY_CHUNK];
    loop {
        let read = file.read(&mut buffer).map_err(|error| {
            RecoverxError::io(format!("could not verify '{}'", path.display()), error)
        })?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex(&hasher.finalize()))
}

fn hex(bytes: &[u8]) -> String {
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        output.push_str(&format!("{byte:02x}"));
    }
    output
}

/// Read up to `max_bytes` of a file's real payload for previewing. Used by
/// the engine; the API returns base64 to the renderer.
pub fn read_file_prefix(
    reader: &mut dyn BlockReader,
    file: &RecoverableFile,
    max_bytes: usize,
) -> Result<Vec<u8>> {
    let limit = max_bytes.min(file.size_bytes.max(1) as usize);
    if let Some(inline) = &file.inline_data {
        return Ok(inline[..inline.len().min(limit)].to_vec());
    }
    let mut output = Vec::with_capacity(limit);
    let mut buffer = vec![0u8; 64 * 1024];
    for extent in &file.extents {
        if output.len() >= limit {
            break;
        }
        let mut remaining = extent.length_bytes.min((limit - output.len()) as u64);
        if extent.sparse {
            output.extend(std::iter::repeat(0u8).take(remaining as usize));
            continue;
        }
        let mut offset = extent.offset_bytes;
        while remaining > 0 {
            let take = remaining.min(buffer.len() as u64) as usize;
            let read = reader.read_at(offset, &mut buffer[..take])?;
            if read == 0 {
                return Err(RecoverxError::DeviceDisconnected {
                    offset,
                    message: "source ended while preparing preview".to_string(),
                });
            }
            output.extend_from_slice(&buffer[..read]);
            offset = offset.saturating_add(read as u64);
            remaining -= read as u64;
        }
    }
    output.truncate(limit);
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::partition::tests::MemoryReader;
    use recoverx_core::modules::quick_scanner::{FileExtent, FileKind, Recoverability};

    #[test]
    fn exports_payload_and_verifies_hash() {
        let mut reader = MemoryReader { data: b"0123456789abcdef".to_vec() };
        let file = RecoverableFile {
            id: "f1".into(),
            name: "hello.txt".into(),
            original_path: Some("/docs/hello.txt".into()),
            size_bytes: 10,
            kind: FileKind::Document,
            recoverability: Recoverability::Good,
            source_offset: Some(2),
            deleted: true,
            preview_available: true,
            extents: vec![FileExtent {
                offset_bytes: 2,
                length_bytes: 10,
                sparse: false,
            }],
            inline_data: None,
        };
        let root = std::env::temp_dir().join(format!("recoverx-export-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let options = RecoveryOptions {
            destination: root.clone(),
            preserve_directory_structure: true,
            overwrite_existing: false,
        };
        let report = SafeRecoveryExporter.export(&mut reader, &[file], &options).unwrap();
        assert_eq!(report.recovered, 1);
        assert_eq!(report.failed, 0);
        let written = fs::read(root.join("docs/hello.txt")).unwrap();
        assert_eq!(&written, b"23456789ab");
        assert!(report.items[0].verified_sha256.as_deref().unwrap().len() == 64);
        fs::remove_dir_all(&root).unwrap();
    }
}
