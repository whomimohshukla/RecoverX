use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use recoverx_core::cancel::ScanControl;
use recoverx_core::error::{RecoverxError, Result};
use recoverx_core::modules::block_reader::BlockReader;
use recoverx_core::modules::disk_imager::{DiskImager, ImageOptions, ImageReport};
use recoverx_core::modules::quick_scanner::ScanStage;
use sha2::{Digest, Sha256};

use crate::util::report_progress;

const HASH_CHUNK: usize = 1024 * 1024;

#[derive(Debug, Default, Clone, Copy)]
pub struct ReadOnlyDiskImager;

impl DiskImager for ReadOnlyDiskImager {
    fn image(
        &self,
        reader: &mut dyn BlockReader,
        options: &ImageOptions,
        control: &dyn ScanControl,
    ) -> Result<ImageReport> {
        if options.block_size < 512 || options.block_size as usize > 16 * 1024 * 1024 || options.block_size % 512 != 0 {
            return Err(RecoverxError::InvalidArgument(
                "Image block size must be a multiple of 512 bytes between 512 bytes and 16 MiB".to_string(),
            ));
        }
        let total = reader.size_bytes();
        if total == 0 {
            return Err(RecoverxError::InvalidArgument(
                "Source device reports zero bytes; nothing can be imaged".to_string(),
            ));
        }
        let destination = &options.destination;
        if destination.as_os_str().is_empty() {
            return Err(RecoverxError::DestinationRejected(
                "Image destination path is empty".to_string(),
            ));
        }
        let Some(parent) = destination.parent() else {
            return Err(RecoverxError::DestinationRejected(
                "Image destination must be a file inside an existing directory".to_string(),
            ));
        };
        let parent = if parent.as_os_str().is_empty() {
            Path::new(".")
        } else {
            parent
        };
        let parent_meta = fs::metadata(parent).map_err(|error| {
            RecoverxError::DestinationRejected(format!(
                "Image destination directory '{}' cannot be accessed: {error}",
                parent.display()
            ))
        })?;
        if !parent_meta.is_dir() {
            return Err(RecoverxError::DestinationRejected(format!(
                "Image destination parent '{}' is not a directory",
                parent.display()
            )));
        }
        if destination.exists() {
            return Err(RecoverxError::DestinationRejected(format!(
                "Image destination '{}' already exists; choose a new filename",
                destination.display()
            )));
        }

        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or_default();
        let temp_path = temp_sibling(destination, nonce);
        let started = Instant::now();
        let mut bad_ranges: Vec<(u64, u64)> = Vec::new();
        let mut bad_bytes = 0u64;

        let result = (|| -> Result<bool> {
            let mut output = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temp_path)
                .map_err(|error| {
                    RecoverxError::io(
                        format!("could not create partial image '{}'", temp_path.display()),
                        error,
                    )
                })?;
            let block_size = options.block_size as usize;
            let mut buffer = vec![0u8; block_size];
            let mut hasher = Sha256::new();
            let mut offset = 0u64;
            let bytes_per_progress = (4 * 1024 * 1024usize).max(block_size);
            let mut since_report = 0usize;
            report_progress(control, started, ScanStage::Imaging, 0, total, 0);
            while offset < total {
                if control.is_cancelled() {
                    return Err(RecoverxError::Cancelled(
                        "Disk imaging was cancelled; no partial image was kept".to_string(),
                    ));
                }
                let take = (total - offset).min(block_size as u64) as usize;
                let block = &mut buffer[..take];
                let read_result = read_block(reader, offset, block);
                match read_result {
                    Ok(read) if read == take => {
                        output.write_all(block).map_err(|error| {
                            RecoverxError::io(
                                format!("failed writing image at offset {offset}"),
                                error,
                            )
                        })?;
                        hasher.update(block);
                    }
                    Ok(read) => {
                        if read > 0 {
                            output.write_all(&block[..read]).map_err(|error| {
                                RecoverxError::io(
                                    format!("failed writing image at offset {offset}"),
                                    error,
                                )
                            })?;
                            hasher.update(&block[..read]);
                        }
                        let missing_from = offset + read as u64;
                        let missing_len = (take - read) as u64;
                        for byte in &mut block[read..] {
                            *byte = 0;
                        }
                        let zeros = &block[read..];
                        output.write_all(zeros).map_err(|error| {
                            RecoverxError::io(
                                format!("failed writing zero fill at offset {offset}"),
                                error,
                            )
                        })?;
                        hasher.update(zeros);
                        bad_ranges.push((missing_from, missing_len));
                        bad_bytes = bad_bytes.saturating_add(missing_len);
                    }
                    Err(RecoverxError::Io { .. }) => {
                        // Unreadable block: zero-fill and record the range so a
                        // forensic map is produced instead of hiding damage.
                        for byte in block.iter_mut() {
                            *byte = 0;
                        }
                        output.write_all(block).map_err(|error| {
                            RecoverxError::io(
                                format!("failed writing zero fill at offset {offset}"),
                                error,
                            )
                        })?;
                        hasher.update(block);
                        bad_ranges.push((offset, take as u64));
                        bad_bytes = bad_bytes.saturating_add(take as u64);
                    }
                    Err(error) => return Err(error),
                }
                offset = offset.saturating_add(take as u64);
                since_report += take;
                if since_report >= bytes_per_progress || offset >= total {
                    since_report = 0;
                    report_progress(control, started, ScanStage::Imaging, offset, total, bad_ranges.len() as u64);
                }
            }
            output.sync_all().map_err(|error| {
                RecoverxError::io(
                    format!("could not flush partial image '{}'", temp_path.display()),
                    error,
                )
            })?;
            drop(output);
            let expected_hash = hasher.finalize();

            let mut verified = false;
            if options.verify_after_write {
                report_progress(control, started, ScanStage::Verifying, 0, total, bad_ranges.len() as u64);
                let mut verify_file = File::open(&temp_path).map_err(|error| {
                    RecoverxError::io(
                        format!("could not reopen partial image '{}'", temp_path.display()),
                        error,
                    )
                })?;
                let mut verify_hasher = Sha256::new();
                let mut verify_buffer = vec![0u8; HASH_CHUNK];
                let mut verified_bytes = 0u64;
                loop {
                    if control.is_cancelled() {
                        return Err(RecoverxError::Cancelled(
                            "Disk imaging verification was cancelled; no partial image was kept".to_string(),
                        ));
                    }
                    let read = verify_file.read(&mut verify_buffer).map_err(|error| {
                        RecoverxError::io(
                            format!("could not verify partial image '{}'", temp_path.display()),
                            error,
                        )
                    })?;
                    if read == 0 {
                        break;
                    }
                    verify_hasher.update(&verify_buffer[..read]);
                    verified_bytes = verified_bytes.saturating_add(read as u64);
                    report_progress(control, started, ScanStage::Verifying, verified_bytes, total, bad_ranges.len() as u64);
                }
                if verify_hasher.finalize() != expected_hash {
                    return Err(RecoverxError::Io {
                        context: "disk image verification failed: written bytes do not match the source stream".to_string(),
                        source: std::io::Error::new(std::io::ErrorKind::InvalidData, "hash mismatch"),
                    });
                }
                verified = true;
            }

            fs::rename(&temp_path, destination).map_err(|error| {
                RecoverxError::io(
                    format!("could not finalize disk image '{}'", destination.display()),
                    error,
                )
            })?;
            Ok(verified)
        })();

        let verified = match result {
            Ok(verified) => verified,
            Err(error) => {
                let _ = fs::remove_file(&temp_path);
                return Err(error);
            }
        };

        let mut map_file: Option<PathBuf> = None;
        if !bad_ranges.is_empty() {
            let map_path = PathBuf::from(format!("{}.badblocks.txt", destination.display()));
            let mut content = String::new();
            content.push_str("# RecoverX bad block map: offset_bytes\tlength_bytes\n");
            for (offset, length) in &bad_ranges {
                content.push_str(&format!("{offset}\t{length}\n"));
            }
            fs::write(&map_path, content).map_err(|error| {
                RecoverxError::io(
                    format!("image was written but bad block map '{}' failed", map_path.display()),
                    error,
                )
            })?;
            map_file = Some(map_path);
        }

        report_progress(control, started, ScanStage::Completed, total, total, bad_ranges.len() as u64);
        Ok(ImageReport {
            destination: destination.clone(),
            bytes_written: total,
            bad_sectors: bad_bytes / 512,
            map_file,
            verified,
            cancelled: false,
        })
    }
}

fn read_block(reader: &mut dyn BlockReader, offset: u64, buffer: &mut [u8]) -> Result<usize> {
    let mut filled = 0usize;
    while filled < buffer.len() {
        let read = reader.read_at(offset.saturating_add(filled as u64), &mut buffer[filled..])?;
        if read == 0 {
            break;
        }
        filled += read;
    }
    Ok(filled)
}

fn temp_sibling(destination: &Path, nonce: u128) -> PathBuf {
    let name = destination
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "image".to_string());
    destination
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(format!(".{name}.recoverx-image-part-{}-{nonce}", std::process::id()))
}

/// Read back an existing image file hash; helper for tests and future verify UI.
pub fn sha256_path(path: &Path) -> Result<String> {
    let mut file = File::open(path).map_err(|error| {
        RecoverxError::io(format!("could not open '{}'", path.display()), error)
    })?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; HASH_CHUNK];
    loop {
        let read = file.read(&mut buffer).map_err(|error| {
            RecoverxError::io(format!("could not read '{}'", path.display()), error)
        })?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    let digest = hasher.finalize();
    Ok(digest.iter().map(|byte| format!("{byte:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::partition::tests::MemoryReader;
    use recoverx_core::cancel::BasicScanControl;

    #[test]
    fn images_source_and_verifies() {
        let data: Vec<u8> = (0..8192u32).map(|value| (value % 251) as u8).collect();
        let mut reader = MemoryReader { data: data.clone() };
        let root = std::env::temp_dir().join(format!("recoverx-image-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let destination = root.join("disk.img");
        let control = BasicScanControl::new();
        let report = ReadOnlyDiskImager
            .image(
                &mut reader,
                &ImageOptions {
                    destination: destination.clone(),
                    block_size: 4096,
                    verify_after_write: true,
                },
                &control,
            )
            .unwrap();
        assert_eq!(report.bytes_written, data.len() as u64);
        assert_eq!(report.bad_sectors, 0);
        assert!(report.verified);
        assert_eq!(fs::read(&destination).unwrap(), data);
        fs::remove_dir_all(&root).unwrap();
    }
}
