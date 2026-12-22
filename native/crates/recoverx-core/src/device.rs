use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    Windows,
    Linux,
    Unsupported,
}

impl Platform {
    pub fn current() -> Self {
        #[cfg(target_os = "windows")]
        {
            Platform::Windows
        }
        #[cfg(target_os = "linux")]
        {
            Platform::Linux
        }
        #[cfg(not(any(target_os = "windows", target_os = "linux")))]
        {
            Platform::Unsupported
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Platform::Windows => "windows",
            Platform::Linux => "linux",
            Platform::Unsupported => "unsupported",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DeviceKind {
    Disk,
    Volume,
}

/// Result of a non-destructive read-only open probe on a device node.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccessState {
    pub readable: bool,
    pub requires_elevation: bool,
    pub code: String,
    pub message: String,
}

impl AccessState {
    pub fn readable() -> Self {
        Self {
            readable: true,
            requires_elevation: false,
            code: "ok".to_string(),
            message: "Read-only access is available".to_string(),
        }
    }

    pub fn requires_elevation(message: impl Into<String>) -> Self {
        Self {
            readable: false,
            requires_elevation: true,
            code: "permission_denied".to_string(),
            message: message.into(),
        }
    }

    pub fn unavailable(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            readable: false,
            requires_elevation: false,
            code: code.into(),
            message: message.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileSystemInfo {
    #[serde(rename = "type")]
    pub fs_type: String,
    pub label: Option<String>,
    pub uuid: Option<String>,
    pub mount_points: Vec<String>,
}

impl FileSystemInfo {
    pub fn new(
        fs_type: impl Into<String>,
        label: Option<String>,
        uuid: Option<String>,
        mount_points: Vec<String>,
    ) -> Self {
        Self {
            fs_type: fs_type.into(),
            label,
            uuid,
            mount_points,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartitionInfo {
    pub id: String,
    pub name: String,
    pub path: String,
    pub number: Option<u32>,
    pub offset_bytes: Option<u64>,
    pub size_bytes: u64,
    pub removable: bool,
    pub read_only: bool,
    pub filesystem: Option<FileSystemInfo>,
    pub mount_points: Vec<String>,
    pub access: AccessState,
}

/// A physical disk (with child partitions/volumes) exposed by the platform.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub id: String,
    pub name: String,
    /// OS device path opened read-only by the native block reader.
    pub path: String,
    pub kind: DeviceKind,
    pub bus: String,
    pub vendor: Option<String>,
    pub model: Option<String>,
    pub serial: Option<String>,
    pub size_bytes: u64,
    pub logical_sector_size: Option<u32>,
    pub physical_sector_size: Option<u32>,
    pub removable: bool,
    pub read_only: bool,
    /// True when the device backs the currently running operating system.
    pub system_disk: bool,
    pub filesystem: Option<FileSystemInfo>,
    pub mount_points: Vec<String>,
    pub access: AccessState,
    pub partitions: Vec<PartitionInfo>,
}

impl Device {
    /// Every mount point associated with this disk or any of its partitions.
    pub fn all_mount_points(&self) -> Vec<String> {
        let mut points = self.mount_points.clone();
        for partition in &self.partitions {
            points.extend(partition.mount_points.iter().cloned());
            if let Some(fs) = &partition.filesystem {
                points.extend(fs.mount_points.iter().cloned());
            }
        }
        if let Some(fs) = &self.filesystem {
            points.extend(fs.mount_points.iter().cloned());
        }
        points.sort();
        points.dedup();
        points
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_serializes_to_contract_strings() {
        assert_eq!(serde_json::to_string(&Platform::Linux).unwrap(), "\"linux\"");
        assert_eq!(serde_json::to_string(&Platform::Windows).unwrap(), "\"windows\"");
    }

    #[test]
    fn filesystem_uses_type_key_in_json() {
        let fs = FileSystemInfo::new("exfat", Some("USB".into()), None, vec!["/media/usb".into()]);
        let json = serde_json::to_value(&fs).unwrap();
        assert_eq!(json["type"], "exfat");
        assert_eq!(json["mountPoints"][0], "/media/usb");
        assert!(json.get("fs_type").is_none());
    }
}
