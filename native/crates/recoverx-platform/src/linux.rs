//! Linux block-device discovery and read-only access.
//!
//! Devices are enumerated from `/sys/class/block` (never by probing a
//! hardcoded `/dev/sdX` range), filesystem metadata comes from
//! `/proc/self/mountinfo` plus `/run/udev/data`, and device nodes are located
//! through `/dev/block/<major>:<minor>` or `/dev/<kernel-name>`. This handles
//! `sdX`, `nvmeXnYpZ`, `mmcblkXpY`, `vdX`, `dm-*`, etc.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use recoverx_core::device::{
    AccessState, Device, DeviceKind, FileSystemInfo, PartitionInfo, Platform,
};
use recoverx_core::error::{RecoverxError, Result};
use recoverx_core::modules::block_reader::BlockReader;
use recoverx_core::modules::device_manager::DeviceManager;
use recoverx_core::modules::smart_monitor::{
    SmartAttribute, SmartHealth, SmartMonitor, SmartReport,
};

const SYSFS_SIZE_SECTOR: u64 = 512;

#[derive(Debug, Clone)]
struct MountRecord {
    major_minor: String,
    mount_point: String,
    fs_type: String,
    #[allow(dead_code)]
    source: String,
}

#[derive(Debug, Clone)]
struct BlockEntry {
    name: String,
    sys_link: PathBuf,
    dev: Option<String>,
    is_partition: bool,
    parent_name: Option<String>,
    partition_number: Option<u32>,
}

pub struct LinuxDeviceManager {
    sys_root: PathBuf,
    proc_root: PathBuf,
    dev_root: PathBuf,
    run_root: PathBuf,
}

impl LinuxDeviceManager {
    pub fn new() -> Self {
        Self::with_roots(
            PathBuf::from("/sys"),
            PathBuf::from("/proc"),
            PathBuf::from("/dev"),
            PathBuf::from("/run"),
        )
    }

    /// Construct with alternate roots for fixture-based tests.
    pub fn with_roots(
        sys_root: PathBuf,
        proc_root: PathBuf,
        dev_root: PathBuf,
        run_root: PathBuf,
    ) -> Self {
        Self {
            sys_root,
            proc_root,
            dev_root,
            run_root,
        }
    }

    fn block_class_dir(&self) -> PathBuf {
        self.sys_root.join("class").join("block")
    }

    fn mountinfo_path(&self) -> PathBuf {
        self.proc_root.join("self").join("mountinfo")
    }

    fn collect_entries(&self) -> Result<Vec<BlockEntry>> {
        let class_dir = self.block_class_dir();
        let read_dir = fs::read_dir(&class_dir).map_err(|error| {
            RecoverxError::io(
                format!("failed to enumerate block devices in {}", class_dir.display()),
                error,
            )
        })?;

        let mut entries = Vec::new();
        for entry in read_dir {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    eprintln!("[linux] skipping unreadable sysfs entry: {error}");
                    continue;
                }
            };
            let name = entry.file_name().to_string_lossy().to_string();
            if is_ignored_block_name(&name) {
                continue;
            }
            let sys_link = entry.path();
            let canonical = fs::canonicalize(&sys_link).unwrap_or_else(|_| sys_link.clone());
            let dev = read_trimmed(&sys_link.join("dev"));
            let partition_number = read_trimmed(&sys_link.join("partition"))
                .and_then(|value| value.parse::<u32>().ok());
            let is_partition = partition_number.is_some();
            let parent_name = if is_partition {
                canonical
                    .parent()
                    .and_then(|parent| parent.file_name())
                    .map(|value| value.to_string_lossy().to_string())
            } else {
                None
            };
            entries.push(BlockEntry {
                name,
                sys_link,
                dev,
                is_partition,
                parent_name,
                partition_number,
            });
        }
        Ok(entries)
    }

    fn resolve_device_path(&self, entry: &BlockEntry) -> String {
        if let Some(dev) = &entry.dev {
            let via_block = self.dev_root.join("block").join(dev);
            if via_block.exists() {
                return via_block.to_string_lossy().to_string();
            }
        }
        let direct = self.dev_root.join(&entry.name);
        if direct.exists() || entry.dev.is_none() {
            return direct.to_string_lossy().to_string();
        }
        // The device node may not be visible inside a container; report the
        // canonical /dev/<kernel-name> path while access probing marks it
        // unavailable rather than pretending it exists.
        direct.to_string_lossy().to_string()
    }

    fn udev_fs_info(&self, dev: &Option<String>) -> UdevFsInfo {
        let Some(dev) = dev else {
            return UdevFsInfo::default();
        };
        let path = self.run_root.join("udev").join("data").join(format!("b{dev}"));
        let Ok(content) = fs::read_to_string(path) else {
            return UdevFsInfo::default();
        };
        let mut info = UdevFsInfo::default();
        for line in content.lines() {
            let Some(rest) = line.strip_prefix("E:") else {
                continue;
            };
            let Some((key, value)) = rest.split_once('=') else {
                continue;
            };
            let value = decode_udev_value(value);
            match key {
                "ID_FS_TYPE" => info.fs_type = non_empty(value),
                "ID_FS_LABEL" => info.label = non_empty(value),
                "ID_FS_UUID" => info.uuid = non_empty(value),
                _ => {}
            }
        }
        info
    }
}

#[derive(Debug, Default)]
struct UdevFsInfo {
    fs_type: Option<String>,
    label: Option<String>,
    uuid: Option<String>,
}

impl DeviceManager for LinuxDeviceManager {
    fn platform(&self) -> Platform {
        Platform::Linux
    }

    fn list_devices(&self) -> Result<Vec<Device>> {
        let entries = self.collect_entries()?;
        let mount_records = self.load_mounts();
        let mounts_by_dev = group_mounts(&mount_records);

        let system_names = self.find_system_device_names(&entries, &mounts_by_dev);

        let mut disks: Vec<Device> = Vec::new();
        let mut disk_index: HashMap<String, usize> = HashMap::new();

        let mut whole_entries: Vec<&BlockEntry> = entries.iter().filter(|entry| !entry.is_partition).collect();
        whole_entries.sort_by(|a, b| a.name.cmp(&b.name));

        for entry in whole_entries {
            let path = self.resolve_device_path(entry);
            let bus = detect_bus(&entry.name, &entry.sys_link);
            let model = read_device_attr(entry, "model");
            let vendor = read_device_attr(entry, "vendor");
            let serial = read_serial(entry);
            let size_bytes = read_u64_path(&entry.sys_link.join("size"))
                .unwrap_or(0)
                .saturating_mul(SYSFS_SIZE_SECTOR);
            let logical_sector_size = read_u64_path(&entry.sys_link.join("queue/logical_block_size"))
                .and_then(|value| u32::try_from(value).ok());
            let physical_sector_size = read_u64_path(&entry.sys_link.join("queue/physical_block_size"))
                .and_then(|value| u32::try_from(value).ok());
            let removable = read_flag(&entry.sys_link.join("removable"));
            let read_only = read_flag(&entry.sys_link.join("ro"));
            let access = probe_access(&path);
            let filesystem = build_filesystem_info(
                entry.dev.as_deref(),
                &mounts_by_dev,
                &self.udev_fs_info(&entry.dev),
            );
            let mount_points = filesystem
                .as_ref()
                .map(|fs| fs.mount_points.clone())
                .unwrap_or_default();

            let device = Device {
                id: format!("linux:disk:{}", entry.name),
                name: entry.name.clone(),
                path,
                kind: DeviceKind::Disk,
                bus,
                vendor,
                model,
                serial,
                size_bytes,
                logical_sector_size,
                physical_sector_size,
                removable,
                read_only,
                system_disk: system_names.contains(&entry.name),
                filesystem,
                mount_points,
                access,
                partitions: Vec::new(),
            };
            disk_index.insert(entry.name.clone(), disks.len());
            disks.push(device);
        }

        let mut partition_entries: Vec<&BlockEntry> = entries.iter().filter(|entry| entry.is_partition).collect();
        partition_entries.sort_by(|a, b| {
            a.partition_number
                .cmp(&b.partition_number)
                .then_with(|| a.name.cmp(&b.name))
        });

        for entry in partition_entries {
            let Some(parent_name) = entry.parent_name.as_deref() else {
                continue;
            };
            let Some(&index) = disk_index.get(parent_name) else {
                continue;
            };
            let path = self.resolve_device_path(entry);
            let size_bytes = read_u64_path(&entry.sys_link.join("size"))
                .unwrap_or(0)
                .saturating_mul(SYSFS_SIZE_SECTOR);
            let offset_bytes = read_u64_path(&entry.sys_link.join("start"))
                .map(|value| value.saturating_mul(SYSFS_SIZE_SECTOR));
            let read_only = read_flag_maybe(&entry.sys_link.join("ro"))
                .unwrap_or(disks[index].read_only);
            let removable = read_flag_maybe(&entry.sys_link.join("removable"))
                .unwrap_or(disks[index].removable);
            let access = probe_access(&path);
            let filesystem = build_filesystem_info(
                entry.dev.as_deref(),
                &mounts_by_dev,
                &self.udev_fs_info(&entry.dev),
            );
            let mount_points = filesystem
                .as_ref()
                .map(|fs| fs.mount_points.clone())
                .unwrap_or_default();

            let partition = PartitionInfo {
                id: format!("linux:part:{}", entry.name),
                name: entry.name.clone(),
                path,
                number: entry.partition_number,
                offset_bytes,
                size_bytes,
                removable,
                read_only,
                filesystem,
                mount_points,
                access,
            };
            disks[index].partitions.push(partition);
        }

        Ok(disks)
    }
}

impl LinuxDeviceManager {
    fn load_mounts(&self) -> Vec<MountRecord> {
        match fs::read_to_string(self.mountinfo_path()) {
            Ok(content) => parse_mountinfo(&content),
            Err(error) => {
                eprintln!("[linux] could not read mountinfo: {error}");
                Vec::new()
            }
        }
    }

    fn find_system_device_names(
        &self,
        entries: &[BlockEntry],
        mounts_by_dev: &HashMap<String, Vec<MountRecord>>,
    ) -> HashSet<String> {
        let mut names: HashSet<String> = HashSet::new();
        let mut queue: VecDeque<String> = VecDeque::new();

        for entry in entries {
            let Some(dev) = &entry.dev else {
                continue;
            };
            let Some(records) = mounts_by_dev.get(dev) else {
                continue;
            };
            let is_system_mount = records.iter().any(|record| {
                record.mount_point == "/"
                    || record.mount_point == "/boot"
                    || record.mount_point == "/boot/efi"
                    || record.mount_point == "/usr"
            });
            if is_system_mount && names.insert(entry.name.clone()) {
                queue.push_back(entry.name.clone());
            }
        }

        let by_name: HashMap<&str, &BlockEntry> = entries
            .iter()
            .map(|entry| (entry.name.as_str(), entry))
            .collect();

        // Walk partition parents and device-mapper/RAID slaves so the physical
        // backing disk of `/` is also protected in the UI.
        while let Some(name) = queue.pop_front() {
            let Some(entry) = by_name.get(name.as_str()) else {
                continue;
            };
            if entry.is_partition {
                if let Some(parent) = &entry.parent_name {
                    if names.insert(parent.clone()) {
                        queue.push_back(parent.clone());
                    }
                }
            }
            let slaves_dir = entry.sys_link.join("slaves");
            if let Ok(read_dir) = fs::read_dir(slaves_dir) {
                for slave in read_dir.flatten() {
                    let slave_name = slave.file_name().to_string_lossy().to_string();
                    if names.insert(slave_name.clone()) {
                        queue.push_back(slave_name);
                    }
                }
            }
        }

        names
    }
}

fn build_filesystem_info(
    dev: Option<&str>,
    mounts_by_dev: &HashMap<String, Vec<MountRecord>>,
    udev: &UdevFsInfo,
) -> Option<FileSystemInfo> {
    let mount_records = dev.and_then(|value| mounts_by_dev.get(value));
    let mut mount_points: Vec<String> = mount_records
        .map(|records| records.iter().map(|record| record.mount_point.clone()).collect())
        .unwrap_or_default();
    mount_points.sort();
    mount_points.dedup();

    let fs_type = udev
        .fs_type
        .clone()
        .or_else(|| mount_records.and_then(|records| records.first().map(|r| r.fs_type.clone())));

    if fs_type.is_none() && mount_points.is_empty() {
        return None;
    }

    Some(FileSystemInfo::new(
        fs_type.unwrap_or_else(|| "unknown".to_string()),
        udev.label.clone(),
        udev.uuid.clone(),
        mount_points,
    ))
}

fn group_mounts(records: &[MountRecord]) -> HashMap<String, Vec<MountRecord>> {
    let mut map: HashMap<String, Vec<MountRecord>> = HashMap::new();
    for record in records {
        map.entry(record.major_minor.clone())
            .or_default()
            .push(record.clone());
    }
    map
}

fn parse_mountinfo(content: &str) -> Vec<MountRecord> {
    let mut records = Vec::new();
    for line in content.lines() {
        let Some((left, right)) = line.split_once(" - ") else {
            continue;
        };
        let left_fields: Vec<&str> = left.split_whitespace().collect();
        let right_fields: Vec<&str> = right.split_whitespace().collect();
        if left_fields.len() < 5 || right_fields.len() < 2 {
            continue;
        }
        records.push(MountRecord {
            major_minor: left_fields[2].to_string(),
            mount_point: decode_mount_escape(left_fields[4]),
            fs_type: decode_mount_escape(right_fields[0]),
            source: decode_mount_escape(right_fields[1]),
        });
    }
    records
}

fn decode_mount_escape(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'\\' && index + 3 < bytes.len() {
            let digits = &bytes[index + 1..index + 4];
            if digits.iter().all(|byte| (b'0'..=b'7').contains(byte)) {
                let value = (digits[0] - b'0') * 64 + (digits[1] - b'0') * 8 + (digits[2] - b'0');
                output.push(value);
                index += 4;
                continue;
            }
        }
        output.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&output).to_string()
}

fn decode_udev_value(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'\\' && index + 3 < bytes.len() && bytes[index + 1] == b'x' {
            let hex = &bytes[index + 2..index + 4];
            if let Ok(text) = std::str::from_utf8(hex) {
                if let Ok(value) = u8::from_str_radix(text, 16) {
                    output.push(value);
                    index += 4;
                    continue;
                }
            }
        }
        output.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&output).to_string()
}

fn is_ignored_block_name(name: &str) -> bool {
    ["loop", "ram", "zram", "fd"]
        .iter()
        .any(|prefix| name.starts_with(prefix))
}

fn non_empty(value: String) -> Option<String> {
    if value.trim().is_empty() {
        None
    } else {
        Some(value)
    }
}

fn read_trimmed(path: &Path) -> Option<String> {
    fs::read_to_string(path)
        .ok()
        .map(|value| value.trim().trim_matches('\0').to_string())
        .filter(|value| !value.is_empty())
}

fn read_u64_path(path: &Path) -> Option<u64> {
    read_trimmed(path).and_then(|value| value.parse::<u64>().ok())
}

fn read_flag(path: &Path) -> bool {
    read_flag_maybe(path).unwrap_or(false)
}

fn read_flag_maybe(path: &Path) -> Option<bool> {
    read_trimmed(path).map(|value| value == "1")
}

fn read_device_attr(entry: &BlockEntry, attr: &str) -> Option<String> {
    let device_dir = entry.sys_link.join("device");
    if let Some(value) = read_trimmed(&device_dir.join(attr)) {
        return Some(value);
    }
    if let Ok(resolved) = fs::canonicalize(&device_dir) {
        if let Some(value) = read_trimmed(&resolved.join(attr)) {
            return Some(value);
        }
    }
    None
}

fn read_serial(entry: &BlockEntry) -> Option<String> {
    if let Some(serial) = read_device_attr(entry, "serial") {
        return Some(serial);
    }
    // USB mass-storage devices often expose the serial one level above the
    // SCSI device node.
    let device_dir = entry.sys_link.join("device");
    if let Ok(resolved) = fs::canonicalize(&device_dir) {
        if let Some(parent) = resolved.parent() {
            if let Some(serial) = read_trimmed(&parent.join("serial")) {
                return Some(serial);
            }
        }
    }
    None
}

fn detect_bus(name: &str, sys_link: &Path) -> String {
    if name.starts_with("nvme") {
        return "nvme".to_string();
    }
    if name.starts_with("mmcblk") {
        return "mmc".to_string();
    }
    if name.starts_with("vd") {
        return "virtio".to_string();
    }
    if name.starts_with("xvd") {
        return "xen".to_string();
    }
    if name.starts_with("dm-") {
        return "device-mapper".to_string();
    }
    if name.starts_with("md") {
        return "raid".to_string();
    }
    if name.starts_with("sr") {
        return "optical".to_string();
    }

    let device_dir = sys_link.join("device");
    let resolved = fs::canonicalize(&device_dir)
        .map(|path| path.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let haystack = format!("{} {}", resolved, name.to_lowercase());

    if haystack.contains("usb") {
        "usb".to_string()
    } else if haystack.contains("nvme") {
        "nvme".to_string()
    } else if haystack.contains("mmc") {
        "mmc".to_string()
    } else if haystack.contains("virtio") {
        "virtio".to_string()
    } else if haystack.contains("ahci") || haystack.contains("/ata") || haystack.contains("sata") {
        "sata".to_string()
    } else if haystack.contains("scsi") || haystack.contains("sas") {
        "scsi".to_string()
    } else {
        "unknown".to_string()
    }
}

fn probe_access(path: &str) -> AccessState {
    let path_ref = Path::new(path);
    match fs::metadata(path_ref) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return AccessState::unavailable(
                "device_node_missing",
                format!("Device node {path} is not present on this system"),
            );
        }
        Err(error) => {
            return AccessState::unavailable(
                "device_stat_failed",
                format!("Could not inspect {path}: {error}"),
            );
        }
        Ok(_) => {}
    }

    match open_read_only_file(path_ref) {
        Ok(file) => {
            drop(file);
            AccessState::readable()
        }
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
            AccessState::requires_elevation(format!(
                "Root privileges are required to open {path} read-only"
            ))
        }
        Err(error) => AccessState::unavailable(
            "open_failed",
            format!("Could not open {path} read-only: {error}"),
        ),
    }
}

fn open_read_only_file(path: &Path) -> io::Result<File> {
    OpenOptions::new().read(true).open(path)
}

/// True when the effective Linux UID is 0, parsed from `/proc/self/status`
/// without invoking unsafe libc calls.
pub fn is_elevated() -> bool {
    let Ok(status) = fs::read_to_string("/proc/self/status") else {
        return false;
    };
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("Uid:") {
            let fields: Vec<&str> = rest.split_whitespace().collect();
            if fields.len() >= 2 {
                return fields[1] == "0";
            }
        }
    }
    false
}

/// Read-only positioned reader for Linux devices and regular test images.
pub struct LinuxBlockReader {
    file: File,
    device_id: String,
    device_path: String,
    size_bytes: u64,
}

impl LinuxBlockReader {
    pub fn open(device_id: &str, path: &str, size_bytes: u64) -> Result<Self> {
        let path_ref = Path::new(path);
        let file = open_read_only_file(path_ref).map_err(|error| {
            if error.kind() == io::ErrorKind::PermissionDenied {
                RecoverxError::PermissionDenied {
                    message: format!("cannot open {path} read-only"),
                }
            } else if error.kind() == io::ErrorKind::NotFound {
                RecoverxError::DeviceNotFound(format!("{path} does not exist"))
            } else {
                RecoverxError::io(format!("failed to open {path} read-only"), error)
            }
        })?;

        let effective_size = if size_bytes > 0 {
            size_bytes
        } else {
            file.metadata().map(|metadata| metadata.len()).unwrap_or(0)
        };

        Ok(Self {
            file,
            device_id: device_id.to_string(),
            device_path: path.to_string(),
            size_bytes: effective_size,
        })
    }
}

impl BlockReader for LinuxBlockReader {
    fn device_id(&self) -> &str {
        &self.device_id
    }

    fn device_path(&self) -> &str {
        &self.device_path
    }

    fn size_bytes(&self) -> u64 {
        self.size_bytes
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        if offset >= self.size_bytes && self.size_bytes > 0 {
            return Ok(0);
        }
        let mut filled = 0;
        while filled < buf.len() {
            let position = offset.saturating_add(filled as u64);
            match self.file.read_at(&mut buf[filled..], position) {
                Ok(0) => break,
                Ok(read) => filled += read,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(map_read_error(position, error)),
            }
        }
        Ok(filled)
    }
}

fn map_read_error(offset: u64, error: io::Error) -> RecoverxError {
    match error.raw_os_error() {
        // ENXIO / ENODEV: media removed or device disappeared.
        Some(6) | Some(19) => RecoverxError::DeviceDisconnected {
            offset,
            message: error.to_string(),
        },
        Some(5) => RecoverxError::io(format!("I/O error reading offset {offset}"), error),
        _ => RecoverxError::io(format!("read failed at offset {offset}"), error),
    }
}

/// Read-only Linux SMART reader. Prefers `smartctl -j -a` (which only queries
/// the drive; no self-test, repair or write command is ever issued) and
/// reports honest "unknown" health with an explanatory note when the binary or
/// device permissions are unavailable.
pub struct LinuxSmartMonitor {
    device_id: String,
    device_path: String,
}

impl LinuxSmartMonitor {
    pub fn new(device_id: &str, device_path: &str) -> Self {
        Self {
            device_id: device_id.to_string(),
            device_path: device_path.to_string(),
        }
    }
}

impl SmartMonitor for LinuxSmartMonitor {
    fn query(&self, device_id: &str) -> Result<SmartReport> {
        let id = if device_id.is_empty() {
            self.device_id.clone()
        } else {
            device_id.to_string()
        };
        Ok(query_smartctl(&self.device_path, &id))
    }
}

fn find_smartctl() -> Option<PathBuf> {
    for candidate in ["smartctl", "/usr/sbin/smartctl", "/usr/local/sbin/smartctl", "/sbin/smartctl"] {
        let path = PathBuf::from(candidate);
        if candidate.contains('/') {
            if path.is_file() {
                return Some(path);
            }
        } else if Command::new(candidate).arg("--version").output().is_ok() {
            return Some(path);
        }
    }
    None
}

fn unknown_report(device_id: &str, note: String) -> SmartReport {
    SmartReport {
        device_id: device_id.to_string(),
        health: SmartHealth::Unknown,
        temperature_celsius: None,
        power_on_hours: None,
        attributes: Vec::new(),
        note: Some(note),
    }
}

pub(crate) fn query_smartctl(device_path: &str, device_id: &str) -> SmartReport {
    let Some(binary) = find_smartctl() else {
        return unknown_report(
            device_id,
            "smartctl is not installed; install smartmontools to read SMART attributes. No health data was fabricated."
                .to_string(),
        );
    };
    let output = match Command::new(&binary)
        .arg("-j")
        .arg("-a")
        .arg(device_path)
        .output()
    {
        Ok(output) => output,
        Err(error) => {
            return unknown_report(
                device_id,
                format!("Could not execute smartctl read-only query: {error}"),
            )
        }
    };
    let stdout = String::from_utf8_lossy(&output.stdout);
    if stdout.trim().is_empty() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let note = if stderr.is_empty() {
            format!(
                "smartctl returned no JSON for {device_path} (exit status {}).",
                output.status.code().unwrap_or(-1)
            )
        } else {
            format!("smartctl could not read {device_path}: {stderr}")
        };
        return unknown_report(device_id, note);
    }
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&stdout) else {
        return unknown_report(
            device_id,
            format!("smartctl did not return valid JSON for {device_path}."),
        );
    };

    parse_smartctl_value(&value, device_id, device_path)
}

pub(crate) fn parse_smartctl_value(
    value: &serde_json::Value,
    device_id: &str,
    device_path: &str,
) -> SmartReport {
    let mut notes: Vec<String> = Vec::new();
    if let Some(messages) = value.get("smartctl").and_then(|v| v.get("messages")).and_then(|v| v.as_array()) {
        for message in messages {
            if let Some(text) = message.get("string").and_then(|v| v.as_str()) {
                if !text.trim().is_empty() {
                    notes.push(text.trim().to_string());
                }
            }
        }
    }
    let has_payload = value.get("smart_status").is_some()
        || value.get("device").is_some()
        || value.get("ata_smart_attributes").is_some()
        || value.get("nvme_smart_health_information_log").is_some();
    if !has_payload {
        let note = if notes.is_empty() {
            format!("smartctl returned no usable SMART payload for {device_path}.")
        } else {
            notes.join("; ")
        };
        return unknown_report(device_id, note);
    }

    let passed = value
        .get("smart_status")
        .and_then(|v| v.get("passed"))
        .and_then(|v| v.as_bool());

    let nvme = value.get("nvme_smart_health_information_log");
    let mut temperature_celsius = value
        .get("temperature")
        .and_then(|v| v.get("current"))
        .and_then(|v| v.as_i64())
        .filter(|value| (0..=200).contains(value))
        .map(|value| value as u16);
    if temperature_celsius.is_none() {
        temperature_celsius = nvme
            .and_then(|v| v.get("temperature"))
            .and_then(|v| v.as_i64())
            .filter(|value| (0..=200).contains(value))
            .map(|value| value as u16);
        if temperature_celsius.is_none() {
            temperature_celsius = nvme
                .and_then(|v| v.get("temperature_sensors"))
                .and_then(|v| v.as_array())
                .and_then(|values| {
                    values.iter().filter_map(|v| v.as_i64()).find(|v| (0..=200).contains(v))
                })
                .map(|value| value as u16);
        }
    }

    let power_on_hours = value
        .get("power_on_time")
        .and_then(|v| v.get("hours"))
        .and_then(|v| v.as_u64())
        .or_else(|| nvme.and_then(|v| v.get("power_on_hours")).and_then(|v| v.as_u64()));

    let mut attributes = Vec::new();
    let mut any_attribute_failing = false;
    if let Some(table) = value
        .get("ata_smart_attributes")
        .and_then(|v| v.get("table"))
        .and_then(|v| v.as_array())
    {
        for entry in table {
            let id = entry.get("id").and_then(|v| v.as_u64()).unwrap_or(0) as u8;
            let name = entry
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("unknown")
                .to_string();
            let raw_value = entry
                .get("raw")
                .and_then(|v| v.get("value"))
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            let worst = entry.get("worst").and_then(|v| v.as_u64()).unwrap_or(0) as u8;
            let threshold = entry.get("thresh").and_then(|v| v.as_u64()).unwrap_or(0) as u8;
            let when_failed = entry
                .get("when_failed")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            let failing = !when_failed.is_empty() && when_failed != "-";
            if failing {
                any_attribute_failing = true;
            }
            attributes.push(SmartAttribute {
                id,
                name,
                raw_value,
                worst,
                threshold,
                failing,
            });
        }
    }

    let health = match passed {
        Some(false) => SmartHealth::Failing,
        Some(true) if any_attribute_failing => SmartHealth::Warning,
        Some(true) => SmartHealth::Healthy,
        None if any_attribute_failing => SmartHealth::Warning,
        None => SmartHealth::Unknown,
    };

    if nvme.is_some() && attributes.is_empty() {
        notes.push(
            "NVMe device: health, temperature and power-on hours come from the native NVMe SMART log; the ATA attribute table is not applicable."
                .to_string(),
        );
    }
    if notes.is_empty() && health == SmartHealth::Unknown {
        notes.push(format!(
            "smartctl could not determine an overall health status for {device_path}."
        ));
    }

    SmartReport {
        device_id: device_id.to_string(),
        health,
        temperature_celsius,
        power_on_hours,
        attributes,
        note: if notes.is_empty() { None } else { Some(notes.join("; ")) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_root(label: &str) -> PathBuf {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "recoverx-linux-{label}-{}-{n}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn parses_ata_smartctl_json() {
        let value = serde_json::json!({
            "smart_status": { "passed": true },
            "temperature": { "current": 37 },
            "power_on_time": { "hours": 1234 },
            "ata_smart_attributes": {
                "table": [
                    {
                        "id": 5,
                        "name": "Reallocated_Sector_Ct",
                        "value": 100,
                        "worst": 100,
                        "thresh": 10,
                        "when_failed": "",
                        "raw": { "value": 0, "string": "0" }
                    },
                    {
                        "id": 197,
                        "name": "Current_Pending_Sector",
                        "value": 99,
                        "worst": 99,
                        "thresh": 0,
                        "when_failed": "now",
                        "raw": { "value": 8, "string": "8" }
                    }
                ]
            }
        });
        let report = parse_smartctl_value(&value, "linux:disk:test", "/dev/test");
        assert_eq!(report.health, SmartHealth::Warning);
        assert_eq!(report.temperature_celsius, Some(37));
        assert_eq!(report.power_on_hours, Some(1234));
        assert_eq!(report.attributes.len(), 2);
        assert!(report.attributes[1].failing);
        assert_eq!(report.attributes[1].raw_value, 8);
    }

    #[test]
    fn parses_nvme_smartctl_json() {
        let value = serde_json::json!({
            "smart_status": { "passed": true },
            "nvme_smart_health_information_log": {
                "temperature": 42,
                "power_on_hours": 88,
                "percentage_used": 3
            }
        });
        let report = parse_smartctl_value(&value, "linux:disk:nvme", "/dev/nvme0n1");
        assert_eq!(report.health, SmartHealth::Healthy);
        assert_eq!(report.temperature_celsius, Some(42));
        assert_eq!(report.power_on_hours, Some(88));
        assert!(report.attributes.is_empty());
        assert!(report.note.as_deref().unwrap_or("").contains("NVMe"));
    }

    #[test]
    fn reports_unknown_with_real_smartctl_messages() {
        let value = serde_json::json!({
            "smartctl": {
                "messages": [
                    { "string": "Smartctl open device: /dev/sda failed: Permission denied", "severity": "error" }
                ],
                "exit_status": 2
            }
        });
        let report = parse_smartctl_value(&value, "linux:disk:test", "/dev/sda");
        assert_eq!(report.health, SmartHealth::Unknown);
        assert_eq!(report.temperature_celsius, None);
        assert!(report.attributes.is_empty());
        assert!(report.note.as_deref().unwrap_or("").contains("Permission denied"));
    }

    #[test]
    fn failing_smart_status_is_never_downgraded() {
        let value = serde_json::json!({
            "smart_status": { "passed": false },
            "temperature": { "current": 999 },
            "ata_smart_attributes": { "table": [] }
        });
        let report = parse_smartctl_value(&value, "linux:disk:test", "/dev/test");
        assert_eq!(report.health, SmartHealth::Failing);
        assert_eq!(report.temperature_celsius, None);
    }

    #[test]
    fn parses_mountinfo_with_escapes() {
        let sample = "36 35 98:0 / /mnt/my\\040disk rw,noatime master:1 - ext4 /dev/sda1 rw\n";
        let records = parse_mountinfo(sample);
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].major_minor, "98:0");
        assert_eq!(records[0].mount_point, "/mnt/my disk");
        assert_eq!(records[0].fs_type, "ext4");
    }

    #[test]
    fn enumerates_fixture_sysfs_without_hardcoded_names() {
        // Build a disposable sysfs-like tree for a device named `nvme0n1`
        // with a single partition `nvme0n1p1`; also include a `loop0` that
        // must be ignored.
        let root = temp_root("fixture");
        let sys = root.join("sys");
        let proc = root.join("proc");
        let dev = root.join("dev");
        let run = root.join("run");
        fs::create_dir_all(sys.join("class/block")).unwrap();
        fs::create_dir_all(proc.join("self")).unwrap();
        fs::create_dir_all(&dev).unwrap();
        fs::create_dir_all(run.join("udev/data")).unwrap();

        let disk = sys.join("devices/pci0000:00/nvme0n1");
        fs::create_dir_all(disk.join("device")).unwrap();
        fs::create_dir_all(disk.join("queue")).unwrap();
        fs::write(disk.join("dev"), "259:0\n").unwrap();
        fs::write(disk.join("size"), "204800\n").unwrap();
        fs::write(disk.join("removable"), "0\n").unwrap();
        fs::write(disk.join("ro"), "0\n").unwrap();
        fs::write(disk.join("queue/logical_block_size"), "512\n").unwrap();
        fs::write(disk.join("queue/physical_block_size"), "4096\n").unwrap();
        fs::write(disk.join("device/model"), "Fixture NVMe\n").unwrap();

        let part = disk.join("nvme0n1p1");
        fs::create_dir_all(&part).unwrap();
        fs::write(part.join("dev"), "259:1\n").unwrap();
        fs::write(part.join("partition"), "1\n").unwrap();
        fs::write(part.join("start"), "2048\n").unwrap();
        fs::write(part.join("size"), "202752\n").unwrap();
        fs::write(part.join("ro"), "0\n").unwrap();

        let loop0 = sys.join("devices/virtual/block/loop0");
        fs::create_dir_all(&loop0).unwrap();
        fs::write(loop0.join("dev"), "7:0\n").unwrap();

        std::os::unix::fs::symlink(&disk, sys.join("class/block/nvme0n1")).unwrap();
        std::os::unix::fs::symlink(&part, sys.join("class/block/nvme0n1p1")).unwrap();
        std::os::unix::fs::symlink(&loop0, sys.join("class/block/loop0")).unwrap();

        fs::write(
            proc.join("self/mountinfo"),
            "36 35 259:1 / / rw,relatime - ext4 /dev/nvme0n1p1 rw\n",
        )
        .unwrap();
        fs::write(
            run.join("udev/data/b259:1"),
            "E:ID_FS_TYPE=ext4\nE:ID_FS_LABEL=Root\nE:ID_FS_UUID=abc-123\n",
        )
        .unwrap();

        let manager = LinuxDeviceManager::with_roots(sys, proc, dev, run);
        let devices = manager.list_devices().expect("fixture discovery should succeed");
        assert_eq!(devices.len(), 1, "loop device must be filtered");
        let disk = &devices[0];
        assert_eq!(disk.name, "nvme0n1");
        assert_eq!(disk.bus, "nvme");
        assert_eq!(disk.model.as_deref(), Some("Fixture NVMe"));
        assert_eq!(disk.size_bytes, 204800 * 512);
        assert_eq!(disk.logical_sector_size, Some(512));
        assert_eq!(disk.physical_sector_size, Some(4096));
        assert!(disk.system_disk);
        assert_eq!(disk.partitions.len(), 1);
        let part = &disk.partitions[0];
        assert_eq!(part.name, "nvme0n1p1");
        assert_eq!(part.offset_bytes, Some(2048 * 512));
        assert_eq!(part.size_bytes, 202752 * 512);
        let filesystem = part.filesystem.as_ref().expect("filesystem metadata");
        assert_eq!(filesystem.fs_type, "ext4");
        assert_eq!(filesystem.label.as_deref(), Some("Root"));
        assert_eq!(filesystem.uuid.as_deref(), Some("abc-123"));
        assert_eq!(filesystem.mount_points, vec!["/".to_string()]);

        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn block_reader_is_read_only_and_reads_positioned_bytes() {
        let root = temp_root("reader");
        let image = root.join("image.bin");
        let mut file = File::create(&image).unwrap();
        file.write_all(b"RECOVERX-TEST-IMAGE").unwrap();
        drop(file);

        let mut reader = LinuxBlockReader::open("test:image", image.to_str().unwrap(), 0).unwrap();
        assert!(reader.is_read_only());
        assert_eq!(reader.size_bytes(), 19);
        let mut buf = [0u8; 8];
        reader.read_exact_at(9, &mut buf).unwrap();
        assert_eq!(&buf, b"TEST-IMA");
        let mut eof = [0u8; 4];
        assert_eq!(reader.read_at(100, &mut eof).unwrap(), 0);

        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn host_discovery_returns_structured_devices() {
        let manager = LinuxDeviceManager::new();
        let devices = manager.list_devices().expect("host discovery should not fail");
        for device in &devices {
            assert!(!device.id.is_empty());
            assert!(!device.path.is_empty());
            assert!(device.path.starts_with("/dev/"));
            assert!(device.id.starts_with("linux:disk:"));
        }
    }
}

