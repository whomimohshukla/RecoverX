use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::device::Device;
use crate::error::{RecoverxError, Result};

/// Result of verifying a recovery destination directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DestinationValidation {
    pub requested_path: PathBuf,
    pub canonical_path: PathBuf,
    pub writable: bool,
    pub source_mount_points_checked: Vec<String>,
}

/// Validate that `destination` is a safe place to write recovered data for
/// `source`:
///
/// * it must exist and be a directory (symlinks are resolved first),
/// * it must not equal or live beneath any mount point of the source disk or
///   any of its partitions,
/// * it must contain no component matching the source device path,
/// * a temporary probe file must be creatable and removable.
///
/// This is deliberately conservative: if a source disk is the system disk
/// with `/` mounted, no local directory is accepted.
pub fn validate_destination(source: &Device, destination: &Path) -> Result<DestinationValidation> {
    if destination.as_os_str().is_empty() {
        return Err(RecoverxError::DestinationRejected(
            "Destination path is empty".to_string(),
        ));
    }

    let metadata = fs::metadata(destination).map_err(|error| {
        RecoverxError::DestinationRejected(format!(
            "Destination '{}' cannot be accessed: {error}",
            destination.display()
        ))
    })?;
    if !metadata.is_dir() {
        return Err(RecoverxError::DestinationRejected(format!(
            "Destination '{}' is not a directory",
            destination.display()
        )));
    }

    let canonical_destination = fs::canonicalize(destination).map_err(|error| {
        RecoverxError::DestinationRejected(format!(
            "Destination '{}' could not be resolved: {error}",
            destination.display()
        ))
    })?;

    let source_device_path = Path::new(&source.path);
    if canonical_destination == source_device_path {
        return Err(RecoverxError::DestinationRejected(
            "Destination must not be the source device".to_string(),
        ));
    }

    let mount_points = source.all_mount_points();
    for mount_point in &mount_points {
        let mount_path = Path::new(mount_point);
        if mount_point.is_empty() {
            continue;
        }
        let canonical_mount = fs::canonicalize(mount_path).unwrap_or_else(|_| mount_path.to_path_buf());
        if canonical_destination == canonical_mount || canonical_destination.starts_with(&canonical_mount) {
            return Err(RecoverxError::DestinationRejected(format!(
                "Destination '{}' is on the source device mount '{}'. Choose a different physical drive.",
                canonical_destination.display(),
                mount_point
            )));
        }
    }

    verify_destination_writable(&canonical_destination)?;

    Ok(DestinationValidation {
        requested_path: destination.to_path_buf(),
        canonical_path: canonical_destination,
        writable: true,
        source_mount_points_checked: mount_points,
    })
}

/// Create and immediately remove a uniquely named probe file to verify that
/// the destination is genuinely writable. No recovered data is written here.
pub fn verify_destination_writable(destination: &Path) -> Result<()> {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    let probe = destination.join(format!(".recoverx-write-test-{}-{nonce}", std::process::id()));

    let result = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe);

    match result {
        Ok(file) => {
            drop(file);
            if let Err(error) = fs::remove_file(&probe) {
                return Err(RecoverxError::io(
                    format!("failed to remove destination probe '{}'", probe.display()),
                    error,
                ));
            }
            Ok(())
        }
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
            Err(RecoverxError::PermissionDenied {
                message: format!("destination '{}' is not writable", destination.display()),
            })
        }
        Err(error) => Err(RecoverxError::io(
            format!("destination '{}' is not writable", destination.display()),
            error,
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::{AccessState, DeviceKind};
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(label: &str) -> PathBuf {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "recoverx-safety-{label}-{}-{n}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn disk_with_mount(mount: &str) -> Device {
        Device {
            id: "linux:disk:test".to_string(),
            name: "test".to_string(),
            path: "/dev/test".to_string(),
            kind: DeviceKind::Disk,
            bus: "usb".to_string(),
            vendor: None,
            model: None,
            serial: None,
            size_bytes: 1024,
            logical_sector_size: Some(512),
            physical_sector_size: Some(512),
            removable: true,
            read_only: false,
            system_disk: false,
            filesystem: None,
            mount_points: vec![],
            access: AccessState::readable(),
            partitions: vec![crate::device::PartitionInfo {
                id: "linux:part:test1".to_string(),
                name: "test1".to_string(),
                path: "/dev/test1".to_string(),
                number: Some(1),
                offset_bytes: Some(0),
                size_bytes: 1024,
                removable: true,
                read_only: false,
                filesystem: None,
                mount_points: vec![mount.to_string()],
                access: AccessState::readable(),
            }],
        }
    }

    #[test]
    fn rejects_destination_inside_source_mount() {
        let source_mount = temp_dir("source-mount");
        let destination = source_mount.join("recovered");
        fs::create_dir_all(&destination).unwrap();
        let source = disk_with_mount(source_mount.to_str().unwrap());

        let result = validate_destination(&source, &destination);
        assert!(matches!(result, Err(RecoverxError::DestinationRejected(_))));

        fs::remove_dir_all(&source_mount).unwrap();
    }

    #[test]
    fn accepts_writable_destination_outside_source_mounts() {
        let source_mount = temp_dir("source-other");
        let destination = temp_dir("destination");
        let source = disk_with_mount(source_mount.to_str().unwrap());

        let validation = validate_destination(&source, &destination).expect("should validate");
        assert!(validation.writable);
        assert!(validation.source_mount_points_checked.contains(&source_mount.to_string_lossy().to_string()));

        fs::remove_dir_all(&source_mount).unwrap();
        fs::remove_dir_all(&destination).unwrap();
    }

    #[test]
    fn rejects_missing_destination() {
        let source = disk_with_mount("/nonexistent/recoverx-mount");
        let missing = std::env::temp_dir().join("recoverx-does-not-exist-xyz");
        let result = validate_destination(&source, &missing);
        assert!(matches!(result, Err(RecoverxError::DestinationRejected(_))));
    }

    #[test]
    fn rejects_non_directory_destination() {
        let source = disk_with_mount("/nonexistent/recoverx-mount");
        let dir = temp_dir("not-a-dir");
        let file = dir.join("destination.txt");
        fs::write(&file, b"x").unwrap();
        let result = validate_destination(&source, &file);
        assert!(matches!(result, Err(RecoverxError::DestinationRejected(_))));
        fs::remove_dir_all(&dir).unwrap();
    }
}
