//! Windows physical disk and volume discovery plus read-only raw access.
//!
//! # Unsafe code isolation
//!
//! Every Win32 FFI call in this file lives inside a small function with a
//! `// SAFETY:` comment. All unsafe blocks are confined to this module; the
//! public API exposes only safe Rust types implementing `DeviceManager` and
//! `BlockReader`. Source devices are opened with `GENERIC_READ` only (never
//! `GENERIC_WRITE`), no write/format/repair ioctl is issued, and no partition
//! or volume is mounted, locked, or modified.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::c_void;
use std::fs::File;
use std::io;
use std::os::windows::fs::FileExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, RawHandle};
use std::ptr;

use recoverx_core::device::{
    AccessState, Device, DeviceKind, FileSystemInfo, PartitionInfo, Platform,
};
use recoverx_core::error::{RecoverxError, Result};
use recoverx_core::modules::block_reader::BlockReader;
use recoverx_core::modules::device_manager::DeviceManager;
use recoverx_core::modules::smart_monitor::{SmartHealth, SmartMonitor, SmartReport};

use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW,
    SetupDiGetDeviceInterfaceDetailW, DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, HDEVINFO,
    SP_DEVICE_INTERFACE_DATA, SP_DEVICE_INTERFACE_DETAIL_DATA_W,
};
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ACCESS_DENIED, ERROR_CRC, ERROR_DEVICE_NOT_CONNECTED,
    ERROR_FILE_NOT_FOUND, ERROR_GEN_FAILURE, ERROR_IO_DEVICE,
    ERROR_MEDIA_CHANGED, ERROR_NO_MORE_ITEMS, ERROR_NOT_READY, ERROR_PATH_NOT_FOUND,
    ERROR_SECTOR_NOT_FOUND, ERROR_UNRECOGNIZED_MEDIA, GENERIC_READ, HANDLE,
    INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Security::{
    GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FindFirstVolumeW, FindNextVolumeW, FindVolumeClose, GetDriveTypeW, GetFileSizeEx,
    GetVolumeInformationW, GetVolumePathNamesForVolumeNameW, BusTypeAta, BusTypeAtapi,
    BusTypeFileBackedVirtual, BusTypeMmc, BusTypeNvme, BusTypeRAID, BusTypeSas, BusTypeSata,
    BusTypeScsi, BusTypeUfs, BusTypeUsb, BusTypeVirtual, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ,
    FILE_SHARE_WRITE, OPEN_EXISTING, STORAGE_BUS_TYPE,
};
use windows_sys::Win32::Storage::FileSystem::IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS;
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::Ioctl::{
    DISK_EXTENT, DISK_GEOMETRY, GET_LENGTH_INFORMATION, GUID_DEVINTERFACE_DISK,
    IOCTL_DISK_GET_DRIVE_GEOMETRY, IOCTL_DISK_GET_LENGTH_INFO, IOCTL_STORAGE_GET_DEVICE_NUMBER,
    IOCTL_STORAGE_PREDICT_FAILURE, IOCTL_STORAGE_QUERY_PROPERTY, PropertyStandardQuery,
    StorageAccessAlignmentProperty, StorageDeviceProperty, StorageDeviceTemperatureProperty,
    STORAGE_ACCESS_ALIGNMENT_DESCRIPTOR, STORAGE_DEVICE_DESCRIPTOR, STORAGE_DEVICE_NUMBER,
    STORAGE_PREDICT_FAILURE, STORAGE_PROPERTY_QUERY, STORAGE_TEMPERATURE_DATA_DESCRIPTOR,
    STORAGE_TEMPERATURE_VALUE_NOT_REPORTED, VOLUME_DISK_EXTENTS,
};
use windows_sys::Win32::System::SystemInformation::GetWindowsDirectoryW;
use windows_sys::Win32::System::SystemServices::FILE_READ_ONLY_VOLUME;
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows_sys::Win32::System::WindowsProgramming::{
    DRIVE_CDROM, DRIVE_FIXED, DRIVE_RAMDISK, DRIVE_REMOVABLE, DRIVE_REMOTE,
};

pub struct WindowsDeviceManager;

impl WindowsDeviceManager {
    pub fn new() -> Self {
        Self
    }
}

impl Default for WindowsDeviceManager {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone)]
struct DiskInfo {
    path: String,
    size_bytes: u64,
    logical_sector_size: Option<u32>,
    physical_sector_size: Option<u32>,
    bus: String,
    vendor: Option<String>,
    model: Option<String>,
    serial: Option<String>,
    removable: bool,
    access: AccessState,
}

#[derive(Debug, Clone)]
struct VolumeInfo {
    disk_number: Option<u32>,
    partition_number: Option<u32>,
    offset_bytes: Option<u64>,
    size_bytes: u64,
    short_id: String,
    path: String,
    display_name: String,
    filesystem: Option<FileSystemInfo>,
    mount_points: Vec<String>,
    removable: bool,
    read_only: bool,
    system: bool,
    access: AccessState,
}

impl DeviceManager for WindowsDeviceManager {
    fn platform(&self) -> Platform {
        Platform::Windows
    }

    fn list_devices(&self) -> Result<Vec<Device>> {
        let mut disk_numbers: BTreeSet<u32> = BTreeSet::new();
        match enumerate_disk_numbers() {
            Ok(numbers) => disk_numbers.extend(numbers),
            Err(error_code) => {
                eprintln!(
                    "[windows] SetupAPI disk enumeration unavailable (error {error_code}); falling back to volume extents"
                );
            }
        }

        let system_volume_name = windows_volume_name();
        let volumes = match enumerate_volumes(system_volume_name.as_deref()) {
            Ok(volumes) => volumes,
            Err(error) => {
                eprintln!("[windows] volume enumeration failed: {error}");
                Vec::new()
            }
        };

        for volume in &volumes {
            if let Some(number) = volume.disk_number {
                disk_numbers.insert(number);
            }
        }

        let mut disks_by_number: BTreeMap<u32, Device> = BTreeMap::new();
        for number in &disk_numbers {
            let info = read_disk_info(*number);
            let disk = Device {
                id: format!("windows:disk:{number}"),
                name: format!("PhysicalDrive{number}"),
                path: info.path.clone(),
                kind: DeviceKind::Disk,
                bus: info.bus.clone(),
                vendor: info.vendor.clone(),
                model: info.model.clone(),
                serial: info.serial.clone(),
                size_bytes: info.size_bytes,
                logical_sector_size: info.logical_sector_size,
                physical_sector_size: info.physical_sector_size,
                removable: info.removable,
                read_only: false,
                system_disk: false,
                filesystem: None,
                mount_points: Vec::new(),
                access: info.access.clone(),
                partitions: Vec::new(),
            };
            disks_by_number.insert(*number, disk);
        }

        let mut orphan_volumes: Vec<VolumeInfo> = Vec::new();
        for volume in volumes {
            let target_disk = volume.disk_number.and_then(|number| disks_by_number.get_mut(&number));
            let Some(disk) = target_disk else {
                orphan_volumes.push(volume);
                continue;
            };

            let partition = PartitionInfo {
                id: format!("windows:volume:{}", volume.short_id),
                name: volume.display_name.clone(),
                path: volume.path.clone(),
                number: volume.partition_number,
                offset_bytes: volume.offset_bytes,
                size_bytes: volume.size_bytes,
                removable: volume.removable,
                read_only: volume.read_only,
                filesystem: volume.filesystem.clone(),
                mount_points: volume.mount_points.clone(),
                access: volume.access.clone(),
            };
            if volume.removable {
                disk.removable = true;
            }
            if volume.system {
                disk.system_disk = true;
            }
            if disk.size_bytes == 0 && volume.offset_bytes.is_some() {
                disk.size_bytes = volume
                    .offset_bytes
                    .unwrap_or(0)
                    .saturating_add(volume.size_bytes);
            } else if let Some(offset) = volume.offset_bytes {
                let end = offset.saturating_add(volume.size_bytes);
                if end > disk.size_bytes {
                    disk.size_bytes = end;
                }
            }
            disk.partitions.push(partition);
        }

        let mut devices: Vec<Device> = disks_by_number.into_values().collect();

        for volume in orphan_volumes {
            devices.push(Device {
                id: format!("windows:volume:{}", volume.short_id),
                name: volume.display_name.clone(),
                path: volume.path.clone(),
                kind: DeviceKind::Volume,
                bus: "unknown".to_string(),
                vendor: None,
                model: None,
                serial: None,
                size_bytes: volume.size_bytes,
                logical_sector_size: None,
                physical_sector_size: None,
                removable: volume.removable,
                read_only: volume.read_only,
                system_disk: volume.system,
                filesystem: volume.filesystem.clone(),
                mount_points: volume.mount_points.clone(),
                access: volume.access.clone(),
                partitions: Vec::new(),
            });
        }

        for disk in &mut devices {
            disk.partitions.sort_by(|a, b| {
                a.offset_bytes
                    .cmp(&b.offset_bytes)
                    .then_with(|| a.name.cmp(&b.name))
            });
            disk.partitions.dedup_by(|a, b| a.id == b.id);
        }

        Ok(devices)
    }
}

fn enumerate_disk_numbers() -> std::result::Result<Vec<u32>, u32> {
    let mut numbers = Vec::new();
    // SAFETY: `GUID_DEVINTERFACE_DISK` is a static GUID, null enumerator/hwnd
    // are documented for all device classes, and the returned HDEVINFO is
    // checked and released by `SetupDiHandle`'s Drop implementation.
    let handle = unsafe {
        SetupDiGetClassDevsW(
            &GUID_DEVINTERFACE_DISK,
            ptr::null(),
            ptr::null_mut(),
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        )
    };
    if handle == INVALID_HANDLE_VALUE as HDEVINFO {
        // SAFETY: GetLastError has no preconditions and takes no arguments.
        return Err(unsafe { GetLastError() });
    }
    let _guard = SetupDiHandle(handle);

    for index in 0..2048u32 {
        // SAFETY: SP_DEVICE_INTERFACE_DATA is a plain C struct; zeroing and
        // setting cbSize is the documented initialization pattern.
        let mut interface_data: SP_DEVICE_INTERFACE_DATA = unsafe { std::mem::zeroed() };
        interface_data.cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32;

        // SAFETY: `handle` is a valid HDEVINFO owned by `_guard`; pointers are
        // valid for the duration of the call.
        let ok = unsafe {
            SetupDiEnumDeviceInterfaces(
                handle,
                ptr::null(),
                &GUID_DEVINTERFACE_DISK,
                index,
                &mut interface_data,
            )
        };
        if ok == 0 {
            // SAFETY: GetLastError has no preconditions.
            let error = unsafe { GetLastError() };
            if error == ERROR_NO_MORE_ITEMS {
                break;
            }
            continue;
        }

        let mut required = 0u32;
        // SAFETY: First call intentionally passes null detail buffer to query
        // the required byte count (documented ERROR_INSUFFICIENT_BUFFER flow).
        unsafe {
            SetupDiGetDeviceInterfaceDetailW(
                handle,
                &interface_data,
                ptr::null_mut(),
                0,
                &mut required,
                ptr::null_mut(),
            );
        }
        if required == 0 {
            continue;
        }

        // Use u32 words so the buffer is at least 4-byte aligned for the
        // packed(1)/repr(C) detail structure.
        let mut buffer: Vec<u32> = vec![0; (required as usize + 3) / 4 + 1];
        let detail_ptr = buffer.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
        // SAFETY: `detail_ptr` points to a sufficiently large, aligned buffer.
        unsafe {
            (*detail_ptr).cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
        }
        // SAFETY: Buffer length covers `required` bytes and remains alive for
        // the duration of the call.
        let ok = unsafe {
            SetupDiGetDeviceInterfaceDetailW(
                handle,
                &interface_data,
                detail_ptr,
                required,
                ptr::null_mut(),
                ptr::null_mut(),
            )
        };
        if ok == 0 {
            continue;
        }

        let path = unsafe { detail_path_from_buffer(&buffer, required as usize) };
        let Some(path) = path else {
            continue;
        };

        if let Ok(query_file) = open_device_handle(&path, false) {
            if let Some(number) = query_device_number(&query_file) {
                numbers.push(number);
            }
        } else if let Ok(query_file) = open_device_handle(&path, true) {
            if let Some(number) = query_device_number(&query_file) {
                numbers.push(number);
            }
        }
    }

    Ok(numbers)
}

struct SetupDiHandle(HDEVINFO);

impl Drop for SetupDiHandle {
    fn drop(&mut self) {
        // SAFETY: `self.0` is a valid HDEVINFO returned by SetupDiGetClassDevsW
        // and is destroyed exactly once here.
        unsafe {
            SetupDiDestroyDeviceInfoList(self.0);
        }
    }
}

/// Extract the NUL-terminated UTF-16 device interface path from the aligned
/// detail buffer. Caller guarantees `buffer` holds at least `required` bytes.
unsafe fn detail_path_from_buffer(buffer: &[u32], required: usize) -> Option<String> {
    let offset = std::mem::offset_of!(SP_DEVICE_INTERFACE_DETAIL_DATA_W, DevicePath);
    if required <= offset || buffer.len() * 4 < required {
        return None;
    }
    let char_count = (required - offset) / 2;
    // SAFETY: Buffer is alive and `offset + char_count * 2 <= required` bytes
    // fit inside the allocation because of the check above.
    let slice = std::slice::from_raw_parts((buffer.as_ptr() as *const u8).add(offset) as *const u16, char_count);
    let text = from_wide_until_nul(slice);
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

fn read_disk_info(number: u32) -> DiskInfo {
    let path = format!("\\\\.\\PhysicalDrive{number}");
    let read_result = open_device_handle(&path, true);
    let access = match &read_result {
        Ok(_) => AccessState::readable(),
        Err(code) => access_from_win_error(*code, &path),
    };
    let query_file = match read_result {
        Ok(file) => Some(file),
        Err(_) => open_device_handle(&path, false).ok(),
    };

    let mut size_bytes = 0u64;
    let mut logical_sector_size = None;
    let mut physical_sector_size = None;
    let mut bus = "unknown".to_string();
    let mut vendor = None;
    let mut model = None;
    let mut serial = None;
    let mut removable = false;

    if let Some(file) = query_file.as_ref() {
        if let Some(length) = query_length(file) {
            size_bytes = length;
        }
        if let Some(geometry) = query_geometry(file) {
            if geometry.BytesPerSector > 0 {
                logical_sector_size = Some(geometry.BytesPerSector);
            }
        }
        if let Some(descriptor) = query_storage_descriptor(file) {
            bus = bus_type_name(descriptor.bus_type);
            removable = descriptor.removable;
            vendor = descriptor_string(&descriptor.buffer, descriptor.vendor_offset);
            model = descriptor_string(&descriptor.buffer, descriptor.product_offset);
            serial = descriptor_string(&descriptor.buffer, descriptor.serial_offset);
        }
        if let Some(alignment) = query_alignment(file) {
            if alignment.BytesPerPhysicalSector > 0 {
                physical_sector_size = Some(alignment.BytesPerPhysicalSector);
            }
            if logical_sector_size.is_none() && alignment.BytesPerLogicalSector > 0 {
                logical_sector_size = Some(alignment.BytesPerLogicalSector);
            }
        }
    }

    DiskInfo {
        path,
        size_bytes,
        logical_sector_size,
        physical_sector_size,
        bus,
        vendor,
        model,
        serial,
        removable,
        access,
    }
}

fn enumerate_volumes(system_volume_name: Option<&str>) -> std::result::Result<Vec<VolumeInfo>, RecoverxError> {
    let mut volumes = Vec::new();
    let mut buffer = vec![0u16; 1024];

    // SAFETY: `buffer` is valid for writes of `buffer.len()` UTF-16 units.
    let find_handle = unsafe { FindFirstVolumeW(buffer.as_mut_ptr(), buffer.len() as u32) };
    if find_handle == INVALID_HANDLE_VALUE {
        // SAFETY: GetLastError has no preconditions.
        let error = unsafe { GetLastError() };
        if error == ERROR_NO_MORE_ITEMS || error == ERROR_FILE_NOT_FOUND {
            return Ok(volumes);
        }
        return Err(RecoverxError::io(
            "FindFirstVolumeW failed",
            io::Error::from_raw_os_error(error as i32),
        ));
    }
    let _find_guard = FindVolumeHandle(find_handle);

    let mut index = 0u32;
    loop {
        let volume_name = from_wide_until_nul(&buffer);
        if !volume_name.is_empty() {
            if let Some(volume) = inspect_volume(&volume_name, index, system_volume_name) {
                volumes.push(volume);
                index += 1;
            }
        }

        // SAFETY: find handle is valid and buffer is valid for the call.
        let ok = unsafe { FindNextVolumeW(find_handle, buffer.as_mut_ptr(), buffer.len() as u32) };
        if ok == 0 {
            // SAFETY: GetLastError has no preconditions.
            let error = unsafe { GetLastError() };
            if error != ERROR_NO_MORE_ITEMS {
                eprintln!("[windows] FindNextVolumeW stopped with error {error}");
            }
            break;
        }
    }

    Ok(volumes)
}

struct FindVolumeHandle(HANDLE);

impl Drop for FindVolumeHandle {
    fn drop(&mut self) {
        // SAFETY: Handle was returned by FindFirstVolumeW and is closed once.
        unsafe {
            FindVolumeClose(self.0);
        }
    }
}

fn inspect_volume(
    volume_name: &str,
    index: u32,
    system_volume_name: Option<&str>,
) -> Option<VolumeInfo> {
    let wide_name = to_wide(volume_name);
    // SAFETY: `wide_name` is NUL-terminated UTF-16.
    let drive_type = unsafe { GetDriveTypeW(wide_name.as_ptr()) };
    if drive_type == DRIVE_REMOTE || drive_type == DRIVE_RAMDISK {
        return None;
    }
    if drive_type != DRIVE_FIXED && drive_type != DRIVE_REMOVABLE && drive_type != DRIVE_CDROM {
        return None;
    }

    let mut label_buffer = [0u16; 261];
    let mut fs_buffer = [0u16; 261];
    let mut serial_number = 0u32;
    let mut max_component = 0u32;
    let mut fs_flags = 0u32;
    // SAFETY: All buffers are valid for the specified lengths and remain alive
    // during the call.
    let info_ok = unsafe {
        GetVolumeInformationW(
            wide_name.as_ptr(),
            label_buffer.as_mut_ptr(),
            label_buffer.len() as u32,
            &mut serial_number,
            &mut max_component,
            &mut fs_flags,
            fs_buffer.as_mut_ptr(),
            fs_buffer.len() as u32,
        )
    };
    if info_ok == 0 {
        // SAFETY: GetLastError has no preconditions.
        let error = unsafe { GetLastError() };
        if drive_type == DRIVE_CDROM
            || error == ERROR_NOT_READY
            || error == ERROR_UNRECOGNIZED_MEDIA
        {
            return None;
        }
    }
    let label = if info_ok != 0 {
        non_empty(from_wide_until_nul(&label_buffer))
    } else {
        None
    };
    let fs_type = if info_ok != 0 {
        non_empty(from_wide_until_nul(&fs_buffer))
    } else {
        None
    };
    let read_only = info_ok != 0 && (fs_flags & FILE_READ_ONLY_VOLUME) != 0;

    let mount_points = volume_mount_points(volume_name);
    let short_id = short_volume_id(volume_name);
    let drive_letter = mount_points
        .iter()
        .find_map(|mount| drive_letter_from_mount(mount));
    let display_name = match (&label, &drive_letter) {
        (Some(label), Some(letter)) => format!("{label} ({letter})"),
        (Some(label), None) => label.clone(),
        (None, Some(letter)) => letter.clone(),
        (None, None) => format!("Volume {}", &short_id[..short_id.len().min(8)]),
    };

    let read_result = open_device_handle(volume_name, true);
    let access = match &read_result {
        Ok(_) => AccessState::readable(),
        Err(code) => access_from_win_error(*code, volume_name),
    };
    let query_file = match read_result {
        Ok(file) => Some(file),
        Err(_) => open_device_handle(volume_name, false).ok(),
    };

    let extents = query_file
        .as_ref()
        .and_then(|file| query_volume_extents(file));
    let (disk_number, offset_bytes, extent_size) = match extents {
        Some(extent) => (
            Some(extent.DiskNumber),
            Some(extent.StartingOffset.max(0) as u64),
            extent.ExtentLength.max(0) as u64,
        ),
        None => (None, None, 0),
    };
    let mut size_bytes = query_file
        .as_ref()
        .and_then(|file| query_length(file))
        .unwrap_or(0);
    if size_bytes == 0 {
        size_bytes = extent_size;
    }

    let filesystem = if fs_type.is_some() || !mount_points.is_empty() {
        Some(FileSystemInfo::new(
            fs_type.unwrap_or_else(|| "unknown".to_string()),
            label,
            if serial_number != 0 {
                Some(format!("{serial_number:08X}"))
            } else {
                None
            },
            mount_points.clone(),
        ))
    } else {
        None
    };

    let system = system_volume_name
        .map(|name| name.eq_ignore_ascii_case(volume_name))
        .unwrap_or(false);

    Some(VolumeInfo {
        disk_number,
        partition_number: Some(index),
        offset_bytes,
        size_bytes,
        short_id,
        path: volume_name.to_string(),
        display_name,
        filesystem,
        mount_points,
        removable: drive_type == DRIVE_REMOVABLE,
        read_only,
        system,
        access,
    })
}

fn volume_mount_points(volume_name: &str) -> Vec<String> {
    let wide_name = to_wide(volume_name);
    let mut required = 0u32;
    // SAFETY: Query call with null buffer is the documented length probe.
    unsafe {
        GetVolumePathNamesForVolumeNameW(
            wide_name.as_ptr(),
            ptr::null_mut(),
            0,
            &mut required,
        );
    }
    if required == 0 {
        required = 1024;
    }
    let mut buffer = vec![0u16; required as usize + 2];
    // SAFETY: Buffer is valid for at least `required` UTF-16 units.
    let ok = unsafe {
        GetVolumePathNamesForVolumeNameW(
            wide_name.as_ptr(),
            buffer.as_mut_ptr(),
            buffer.len() as u32,
            &mut required,
        )
    };
    if ok == 0 {
        return Vec::new();
    }
    let mut results = Vec::new();
    let mut start = 0usize;
    while start < buffer.len() {
        let mut end = start;
        while end < buffer.len() && buffer[end] != 0 {
            end += 1;
        }
        if end == start {
            if end < buffer.len() && buffer[end] == 0 {
                // A second consecutive NUL terminates the MULTI_SZ list. A
                // single empty segment after at least one entry is the end.
                if !results.is_empty() {
                    break;
                }
                start += 1;
                continue;
            }
            break;
        }
        results.push(String::from_utf16_lossy(&buffer[start..end]));
        if end >= buffer.len() || buffer[end] != 0 {
            break;
        }
        start = end + 1;
    }
    results.sort();
    results.dedup();
    results
}

fn drive_letter_from_mount(mount: &str) -> Option<String> {
    let bytes = mount.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        Some(mount[..2].to_ascii_uppercase())
    } else {
        None
    }
}

fn short_volume_id(volume_name: &str) -> String {
    if let Some(start) = volume_name.find('{') {
        if let Some(relative_end) = volume_name[start + 1..].find('}') {
            let inner = &volume_name[start + 1..start + 1 + relative_end];
            let cleaned: String = inner
                .chars()
                .map(|ch| if ch.is_ascii_alphanumeric() { ch.to_ascii_lowercase() } else { '-' })
                .collect();
            if !cleaned.is_empty() {
                return cleaned;
            }
        }
    }
    volume_name
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase()
}

fn windows_volume_name() -> Option<String> {
    let mut buffer = [0u16; 260];
    // SAFETY: Buffer is valid for 260 UTF-16 units.
    let length = unsafe { GetWindowsDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) };
    if length == 0 || length as usize >= buffer.len() {
        return None;
    }
    let windows_dir = from_wide_until_nul(&buffer[..length as usize + 1]);
    let bytes = windows_dir.as_bytes();
    if bytes.len() < 2 || bytes[1] != b':' {
        return None;
    }
    let root = format!("{}:\\", &windows_dir[..2]);
    let wide_root = to_wide(&root);
    let mut volume_buffer = [0u16; 260];
    // SAFETY: Buffers are valid and NUL-terminated as required.
    let ok = unsafe {
        windows_sys::Win32::Storage::FileSystem::GetVolumeNameForVolumeMountPointW(
            wide_root.as_ptr(),
            volume_buffer.as_mut_ptr(),
            volume_buffer.len() as u32,
        )
    };
    if ok != 0 {
        let name = from_wide_until_nul(&volume_buffer);
        if !name.is_empty() {
            return Some(name);
        }
    }
    None
}

fn to_wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn from_wide_until_nul(units: &[u16]) -> String {
    let length = units.iter().position(|unit| *unit == 0).unwrap_or(units.len());
    String::from_utf16_lossy(&units[..length])
}

fn non_empty(value: String) -> Option<String> {
    let trimmed = value.trim().to_string();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

fn open_device_handle(path: &str, read_access: bool) -> std::result::Result<File, u32> {
    let wide = to_wide(path);
    let desired_access = if read_access { GENERIC_READ } else { 0 };
    // SAFETY: `wide` is NUL-terminated UTF-16; null security attributes/template
    // are valid; the call opens an existing device read-only when
    // `read_access` is true and never requests GENERIC_WRITE.
    let handle = unsafe {
        CreateFileW(
            wide.as_ptr(),
            desired_access,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            ptr::null(),
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        // SAFETY: GetLastError has no preconditions.
        return Err(unsafe { GetLastError() });
    }
    // SAFETY: Handle is a valid, exclusively owned Win32 HANDLE from
    // CreateFileW. Transferring ownership to `File` closes it on drop.
    let file = unsafe { File::from_raw_handle(handle as RawHandle) };
    Ok(file)
}

fn device_ioctl(
    file: &File,
    code: u32,
    input: Option<&[u8]>,
    output: &mut [u8],
) -> std::result::Result<u32, u32> {
    let mut returned = 0u32;
    let input_ptr = input.map(|bytes| bytes.as_ptr() as *const c_void).unwrap_or(ptr::null());
    let input_len = input.map(|bytes| bytes.len() as u32).unwrap_or(0);
    // SAFETY: `file` owns a valid handle, input/output buffers are valid for
    // their declared lengths, and the OVERLAPPED pointer is null for
    // synchronous device handles. No write ioctl code is ever passed here.
    let ok = unsafe {
        DeviceIoControl(
            file.as_raw_handle() as HANDLE,
            code,
            input_ptr,
            input_len,
            output.as_mut_ptr() as *mut c_void,
            output.len() as u32,
            &mut returned,
            ptr::null_mut(),
        )
    };
    if ok != 0 {
        Ok(returned)
    } else {
        // SAFETY: GetLastError has no preconditions.
        Err(unsafe { GetLastError() })
    }
}

fn query_device_number(file: &File) -> Option<u32> {
    let mut output = [0u8; std::mem::size_of::<STORAGE_DEVICE_NUMBER>()];
    device_ioctl(file, IOCTL_STORAGE_GET_DEVICE_NUMBER, None, &mut output).ok()?;
    // SAFETY: Output buffer is correctly sized for STORAGE_DEVICE_NUMBER and
    // is read_unaligned because the byte buffer has alignment 1.
    let number = unsafe { ptr::read_unaligned(output.as_ptr() as *const STORAGE_DEVICE_NUMBER) };
    Some(number.DeviceNumber)
}

fn query_length(file: &File) -> Option<u64> {
    let mut output = [0u8; std::mem::size_of::<GET_LENGTH_INFORMATION>()];
    if device_ioctl(file, IOCTL_DISK_GET_LENGTH_INFO, None, &mut output).is_ok() {
        // SAFETY: Buffer is sized correctly; unaligned read for byte buffer.
        let info = unsafe { ptr::read_unaligned(output.as_ptr() as *const GET_LENGTH_INFORMATION) };
        if info.Length > 0 {
            return Some(info.Length as u64);
        }
    }
    let mut size = 0i64;
    // SAFETY: `file` is a valid handle and `size` is a valid out pointer.
    let ok = unsafe { GetFileSizeEx(file.as_raw_handle() as HANDLE, &mut size) };
    if ok != 0 && size > 0 {
        Some(size as u64)
    } else {
        None
    }
}

fn query_geometry(file: &File) -> Option<DISK_GEOMETRY> {
    let mut output = [0u8; std::mem::size_of::<DISK_GEOMETRY>()];
    device_ioctl(file, IOCTL_DISK_GET_DRIVE_GEOMETRY, None, &mut output).ok()?;
    // SAFETY: Buffer is correctly sized; unaligned read is valid.
    Some(unsafe { ptr::read_unaligned(output.as_ptr() as *const DISK_GEOMETRY) })
}

struct StorageDescriptor {
    buffer: Vec<u8>,
    vendor_offset: u32,
    product_offset: u32,
    serial_offset: u32,
    bus_type: STORAGE_BUS_TYPE,
    removable: bool,
}

fn query_storage_descriptor(file: &File) -> Option<StorageDescriptor> {
    // SAFETY: STORAGE_PROPERTY_QUERY is a C struct of integers/bytes; zeroing
    // and assigning documented fields is valid.
    let mut query: STORAGE_PROPERTY_QUERY = unsafe { std::mem::zeroed() };
    query.PropertyId = StorageDeviceProperty;
    query.QueryType = PropertyStandardQuery;
    // SAFETY: Converting the struct to bytes for the ioctl input buffer; the
    // struct is plain-old-data with no padding-sensitive pointers.
    let input = unsafe {
        std::slice::from_raw_parts(
            &query as *const STORAGE_PROPERTY_QUERY as *const u8,
            std::mem::size_of::<STORAGE_PROPERTY_QUERY>(),
        )
    };
    let mut output = vec![0u8; 1024];
    let returned = device_ioctl(file, IOCTL_STORAGE_QUERY_PROPERTY, Some(input), &mut output).ok()?;
    if returned < std::mem::size_of::<STORAGE_DEVICE_DESCRIPTOR>() as u32 {
        return None;
    }
    // SAFETY: Buffer is at least size_of descriptor bytes; unaligned read.
    let descriptor = unsafe {
        ptr::read_unaligned(output.as_ptr() as *const STORAGE_DEVICE_DESCRIPTOR)
    };
    Some(StorageDescriptor {
        buffer: output,
        vendor_offset: descriptor.VendorIdOffset,
        product_offset: descriptor.ProductIdOffset,
        serial_offset: descriptor.SerialNumberOffset,
        bus_type: descriptor.BusType,
        removable: descriptor.RemovableMedia != 0,
    })
}

fn query_alignment(file: &File) -> Option<STORAGE_ACCESS_ALIGNMENT_DESCRIPTOR> {
    // SAFETY: Zero-initialized POD query struct.
    let mut query: STORAGE_PROPERTY_QUERY = unsafe { std::mem::zeroed() };
    query.PropertyId = StorageAccessAlignmentProperty;
    query.QueryType = PropertyStandardQuery;
    // SAFETY: Plain-old-data struct viewed as input bytes.
    let input = unsafe {
        std::slice::from_raw_parts(
            &query as *const STORAGE_PROPERTY_QUERY as *const u8,
            std::mem::size_of::<STORAGE_PROPERTY_QUERY>(),
        )
    };
    let mut output = vec![0u8; std::mem::size_of::<STORAGE_ACCESS_ALIGNMENT_DESCRIPTOR>() + 16];
    let returned = device_ioctl(file, IOCTL_STORAGE_QUERY_PROPERTY, Some(input), &mut output).ok()?;
    if returned < std::mem::size_of::<STORAGE_ACCESS_ALIGNMENT_DESCRIPTOR>() as u32 {
        return None;
    }
    // SAFETY: Buffer is large enough; unaligned read is valid.
    Some(unsafe {
        ptr::read_unaligned(output.as_ptr() as *const STORAGE_ACCESS_ALIGNMENT_DESCRIPTOR)
    })
}

fn query_volume_extents(file: &File) -> Option<DISK_EXTENT> {
    let mut output = vec![0u8; 1024];
    let returned = device_ioctl(file, IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS, None, &mut output).ok()?;
    if (returned as usize) < std::mem::size_of::<VOLUME_DISK_EXTENTS>() {
        return None;
    }
    // SAFETY: The kernel returned at least one VOLUME_DISK_EXTENTS structure
    // (8-byte header plus one 24-byte DISK_EXTENT) into the 1024-byte buffer;
    // unaligned read is used for the byte buffer.
    let extents = unsafe { ptr::read_unaligned(output.as_ptr() as *const VOLUME_DISK_EXTENTS) };
    if extents.NumberOfDiskExtents == 0 || (returned as usize) < 8 + std::mem::size_of::<DISK_EXTENT>() {
        return None;
    }
    Some(extents.Extents[0])
}

fn descriptor_string(buffer: &[u8], offset: u32) -> Option<String> {
    if offset == 0 || offset as usize >= buffer.len() {
        return None;
    }
    let slice = &buffer[offset as usize..];
    let end = slice.iter().position(|byte| *byte == 0).unwrap_or(slice.len());
    if end == 0 {
        return None;
    }
    non_empty(String::from_utf8_lossy(&slice[..end]).to_string())
}

fn bus_type_name(bus_type: STORAGE_BUS_TYPE) -> String {
    let name = if bus_type == BusTypeScsi {
        "scsi"
    } else if bus_type == BusTypeAtapi {
        "atapi"
    } else if bus_type == BusTypeAta {
        "ata"
    } else if bus_type == BusTypeUsb {
        "usb"
    } else if bus_type == BusTypeRAID {
        "raid"
    } else if bus_type == BusTypeSas {
        "sas"
    } else if bus_type == BusTypeSata {
        "sata"
    } else if bus_type == BusTypeMmc {
        "mmc"
    } else if bus_type == BusTypeVirtual {
        "virtual"
    } else if bus_type == BusTypeFileBackedVirtual {
        "file-backed-virtual"
    } else if bus_type == BusTypeNvme {
        "nvme"
    } else if bus_type == BusTypeUfs {
        "ufs"
    } else {
        "unknown"
    };
    name.to_string()
}

fn access_from_win_error(error: u32, path: &str) -> AccessState {
    if error == ERROR_ACCESS_DENIED {
        AccessState::requires_elevation(format!(
            "Administrator privileges are required to open {path} read-only"
        ))
    } else if error == ERROR_FILE_NOT_FOUND || error == ERROR_PATH_NOT_FOUND {
        AccessState::unavailable("device_not_found", format!("{path} is not present"))
    } else if error == ERROR_NOT_READY
        || error == ERROR_DEVICE_NOT_CONNECTED
        || error == ERROR_MEDIA_CHANGED
        || error == ERROR_UNRECOGNIZED_MEDIA
    {
        AccessState::unavailable(
            "device_not_ready",
            format!("{path} is not ready or media is not inserted"),
        )
    } else {
        AccessState::unavailable(
            "open_failed",
            format!("Could not open {path} read-only (Windows error {error})"),
        )
    }
}

/// True when the current process token is elevated (Administrator).
pub fn is_elevated() -> bool {
    let mut token: HANDLE = ptr::null_mut();
    // SAFETY: GetCurrentProcess returns a pseudo-handle that does not need
    // closing; `token` is a valid out-pointer.
    let opened = unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) };
    if opened == 0 || token.is_null() {
        return false;
    }
    let mut elevation = TOKEN_ELEVATION {
        TokenIsElevated: 0,
    };
    let mut returned = 0u32;
    // SAFETY: `token` is a valid handle from OpenProcessToken; buffers match
    // the requested TokenElevation information class size.
    let ok = unsafe {
        GetTokenInformation(
            token,
            TokenElevation,
            &mut elevation as *mut TOKEN_ELEVATION as *mut c_void,
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut returned,
        )
    };
    // SAFETY: `token` was opened by OpenProcessToken and is closed exactly once.
    unsafe {
        CloseHandle(token);
    }
    ok != 0 && elevation.TokenIsElevated != 0
}

/// Read-only positioned reader for Windows physical drives and volumes.
pub struct WindowsBlockReader {
    file: File,
    device_id: String,
    device_path: String,
    size_bytes: u64,
}

impl WindowsBlockReader {
    pub fn open(device_id: &str, path: &str, size_bytes: u64) -> Result<Self> {
        let file = open_device_handle(path, true).map_err(|code| match code {
            ERROR_ACCESS_DENIED => RecoverxError::PermissionDenied {
                message: format!("cannot open {path} read-only"),
            },
            ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => {
                RecoverxError::DeviceNotFound(format!("{path} does not exist"))
            }
            ERROR_NOT_READY | ERROR_DEVICE_NOT_CONNECTED | ERROR_MEDIA_CHANGED => {
                RecoverxError::DeviceDisconnected {
                    offset: 0,
                    message: format!("device {path} is not ready or disconnected"),
                }
            }
            other => RecoverxError::io(
                format!("failed to open {path} read-only (Windows error {other})"),
                io::Error::from_raw_os_error(other as i32),
            ),
        })?;

        let effective_size = if size_bytes > 0 {
            size_bytes
        } else {
            query_length(&file).unwrap_or(0)
        };

        Ok(Self {
            file,
            device_id: device_id.to_string(),
            device_path: path.to_string(),
            size_bytes: effective_size,
        })
    }
}

impl BlockReader for WindowsBlockReader {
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
        let mut filled = 0usize;
        while filled < buf.len() {
            let position = offset.saturating_add(filled as u64);
            match self.file.seek_read(&mut buf[filled..], position) {
                Ok(0) => break,
                Ok(read) => filled += read,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(map_windows_read_error(position, error)),
            }
        }
        Ok(filled)
    }
}

fn map_windows_read_error(offset: u64, error: io::Error) -> RecoverxError {
    match error.raw_os_error().map(|code| code as u32) {
        Some(ERROR_DEVICE_NOT_CONNECTED)
        | Some(ERROR_NOT_READY)
        | Some(ERROR_GEN_FAILURE)
        | Some(ERROR_MEDIA_CHANGED) => RecoverxError::DeviceDisconnected {
            offset,
            message: error.to_string(),
        },
        Some(ERROR_CRC) | Some(ERROR_SECTOR_NOT_FOUND) | Some(ERROR_IO_DEVICE) => {
            RecoverxError::io(format!("device read error at offset {offset}"), error)
        }
        _ => RecoverxError::io(format!("read failed at offset {offset}"), error),
    }
}

/// Read-only Windows SMART health query. Uses only
/// `IOCTL_STORAGE_PREDICT_FAILURE` and the storage temperature property query;
/// no self-test, repair, firmware or write ioctl is ever issued. Detailed ATA
/// attribute tables are not exposed by Windows' storage stack, so the report
/// honestly stays attribute-free.
pub struct WindowsSmartMonitor {
    device_id: String,
    device_path: String,
}

impl WindowsSmartMonitor {
    pub fn new(device_id: &str, device_path: &str) -> Self {
        Self {
            device_id: device_id.to_string(),
            device_path: device_path.to_string(),
        }
    }
}

impl SmartMonitor for WindowsSmartMonitor {
    fn query(&self, device_id: &str) -> Result<SmartReport> {
        let id = if device_id.is_empty() {
            self.device_id.clone()
        } else {
            device_id.to_string()
        };
        query_windows_smart(&self.device_path, &id)
    }
}

fn query_windows_smart(device_path: &str, device_id: &str) -> Result<SmartReport> {
    let file = match open_device_handle(device_path, true) {
        Ok(file) => file,
        Err(error) if error == ERROR_ACCESS_DENIED => {
            return Err(RecoverxError::PermissionDenied {
                message: format!("Administrator privileges are required to query SMART for {device_path} read-only"),
            })
        }
        Err(error) => {
            return Err(RecoverxError::io(
                format!("failed to open {device_path} read-only for SMART query (Windows error {error})"),
                io::Error::from_raw_os_error(error as i32),
            ))
        }
    };

    let mut notes: Vec<String> = Vec::new();
    let predict_failure = query_predict_failure(&file);
    let temperature = query_windows_temperature(&file);
    if predict_failure.is_none() {
        notes.push(
            "This device or driver did not return a failure-prediction status for IOCTL_STORAGE_PREDICT_FAILURE."
                .to_string(),
        );
    }
    if temperature.is_none() {
        notes.push("The storage driver did not report a temperature value.".to_string());
    }
    notes.push(
        "Windows exposes failure prediction and temperature only; detailed vendor SMART attribute tables are not available through the storage stack."
            .to_string(),
    );

    let health = match predict_failure {
        Some(true) => SmartHealth::Failing,
        Some(false) => SmartHealth::Healthy,
        None => SmartHealth::Unknown,
    };

    Ok(SmartReport {
        device_id: device_id.to_string(),
        health,
        temperature_celsius: temperature,
        power_on_hours: None,
        attributes: Vec::new(),
        note: Some(notes.join("; ")),
    })
}

fn query_predict_failure(file: &File) -> Option<bool> {
    let mut output = vec![0u8; std::mem::size_of::<STORAGE_PREDICT_FAILURE>()];
    let returned = device_ioctl(file, IOCTL_STORAGE_PREDICT_FAILURE, None, &mut output).ok()?;
    if returned < 4 {
        return None;
    }
    // SAFETY: The kernel returned at least the 4-byte PredictFailure field
    // into the correctly sized byte buffer; unaligned read is valid.
    let failure = unsafe { ptr::read_unaligned(output.as_ptr() as *const STORAGE_PREDICT_FAILURE) };
    Some(failure.PredictFailure != 0)
}

fn query_windows_temperature(file: &File) -> Option<u16> {
    // SAFETY: STORAGE_PROPERTY_QUERY is plain-old-data; zeroing and assigning
    // documented fields is valid.
    let mut query: STORAGE_PROPERTY_QUERY = unsafe { std::mem::zeroed() };
    query.PropertyId = StorageDeviceTemperatureProperty;
    query.QueryType = PropertyStandardQuery;
    // SAFETY: Plain-old-data struct viewed as input bytes for the ioctl.
    let input = unsafe {
        std::slice::from_raw_parts(
            &query as *const STORAGE_PROPERTY_QUERY as *const u8,
            std::mem::size_of::<STORAGE_PROPERTY_QUERY>(),
        )
    };
    let mut output = vec![0u8; std::mem::size_of::<STORAGE_TEMPERATURE_DATA_DESCRIPTOR>() + 128];
    let returned =
        device_ioctl(file, IOCTL_STORAGE_QUERY_PROPERTY, Some(input), &mut output).ok()?;
    if (returned as usize) < std::mem::size_of::<STORAGE_TEMPERATURE_DATA_DESCRIPTOR>() {
        return None;
    }
    // SAFETY: Buffer is large enough and read_unaligned is valid for a byte
    // buffer.
    let descriptor = unsafe {
        ptr::read_unaligned(output.as_ptr() as *const STORAGE_TEMPERATURE_DATA_DESCRIPTOR)
    };
    if descriptor.InfoCount == 0 {
        return None;
    }
    let first = descriptor.TemperatureInfo[0];
    let raw = first.Temperature;
    if raw == STORAGE_TEMPERATURE_VALUE_NOT_REPORTED as i16 {
        return None;
    }
    if !(-40..=150).contains(&raw) {
        return None;
    }
    Some(raw.max(0) as u16)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bus_types_map_to_contract_labels() {
        assert_eq!(bus_type_name(BusTypeNvme), "nvme");
        assert_eq!(bus_type_name(BusTypeUsb), "usb");
        assert_eq!(bus_type_name(BusTypeSata), "sata");
        assert_eq!(bus_type_name(999), "unknown");
    }

    #[test]
    fn extracts_descriptor_strings_with_bounds_checks() {
        let buffer = b"\0\0ACME\0FastDisk\0SN123\0";
        assert_eq!(descriptor_string(buffer, 2).as_deref(), Some("ACME"));
        assert_eq!(descriptor_string(buffer, 7).as_deref(), Some("FastDisk"));
        assert_eq!(descriptor_string(buffer, 16).as_deref(), Some("SN123"));
        assert_eq!(descriptor_string(buffer, 0), None);
        assert_eq!(descriptor_string(buffer, 999), None);
    }

    #[test]
    fn parses_volume_short_id_and_letters() {
        assert_eq!(
            short_volume_id("\\\\?\\Volume{ABCD-1234}\\"),
            "abcd-1234"
        );
        assert_eq!(drive_letter_from_mount("C:\\"), Some("C:".to_string()));
        assert_eq!(drive_letter_from_mount("D:\\Mount\\"), Some("D:".to_string()));
        assert_eq!(drive_letter_from_mount("\\\\server\\share"), None);
    }
}
