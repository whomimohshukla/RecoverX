//! Platform-specific implementations behind RecoverX's common traits.
//!
//! Only the module for the host operating system is compiled. Windows-specific
//! FFI is isolated in `windows.rs`; Linux uses safe sysfs/procfs parsing in
//! `linux.rs`. No implementation opens a source device for writing.

use recoverx_core::device::Device;
use recoverx_core::error::Result;
use recoverx_core::modules::block_reader::BlockReader;
use recoverx_core::modules::device_manager::DeviceManager;
use recoverx_core::modules::smart_monitor::SmartMonitor;

#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(target_os = "windows")]
pub mod windows;

#[cfg(target_os = "linux")]
pub use linux::{is_elevated, LinuxBlockReader, LinuxDeviceManager, LinuxSmartMonitor};

#[cfg(target_os = "windows")]
pub use windows::{is_elevated, WindowsBlockReader, WindowsDeviceManager, WindowsSmartMonitor};

/// Construct the device manager for the current host OS.
#[cfg(target_os = "linux")]
pub fn create_device_manager() -> Box<dyn DeviceManager> {
    Box::new(LinuxDeviceManager::new())
}

#[cfg(target_os = "windows")]
pub fn create_device_manager() -> Box<dyn DeviceManager> {
    Box::new(WindowsDeviceManager::new())
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn create_device_manager() -> Box<dyn DeviceManager> {
    Box::new(UnsupportedDeviceManager)
}

/// Open a source device read-only for the current host OS.
#[cfg(target_os = "linux")]
pub fn open_device_read_only(device: &Device) -> Result<Box<dyn BlockReader>> {
    Ok(Box::new(LinuxBlockReader::open(
        &device.id,
        &device.path,
        device.size_bytes,
    )?))
}

#[cfg(target_os = "windows")]
pub fn open_device_read_only(device: &Device) -> Result<Box<dyn BlockReader>> {
    Ok(Box::new(WindowsBlockReader::open(
        &device.id,
        &device.path,
        device.size_bytes,
    )?))
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn open_device_read_only(_device: &Device) -> Result<Box<dyn BlockReader>> {
    Err(recoverx_core::error::RecoverxError::Unsupported(
        "RecoverX supports Windows and Linux only".to_string(),
    ))
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn is_elevated() -> bool {
    false
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
struct UnsupportedDeviceManager;

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
impl DeviceManager for UnsupportedDeviceManager {
    fn platform(&self) -> recoverx_core::device::Platform {
        recoverx_core::device::Platform::Unsupported
    }

    fn list_devices(&self) -> Result<Vec<Device>> {
        Err(recoverx_core::error::RecoverxError::Unsupported(
            "RecoverX supports Windows and Linux only".to_string(),
        ))
    }
}

/// Open an arbitrary device or image path read-only through the host reader.
#[cfg(target_os = "linux")]
pub fn open_path_read_only(device_id: &str, path: &str, size_bytes: u64) -> Result<Box<dyn BlockReader>> {
    Ok(Box::new(LinuxBlockReader::open(device_id, path, size_bytes)?))
}

#[cfg(target_os = "windows")]
pub fn open_path_read_only(device_id: &str, path: &str, size_bytes: u64) -> Result<Box<dyn BlockReader>> {
    Ok(Box::new(WindowsBlockReader::open(device_id, path, size_bytes)?))
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn open_path_read_only(_device_id: &str, _path: &str, _size_bytes: u64) -> Result<Box<dyn BlockReader>> {
    Err(recoverx_core::error::RecoverxError::Unsupported(
        "RecoverX supports Windows and Linux only".to_string(),
    ))
}

/// Construct a read-only SMART monitor bound to a physical disk path.
#[cfg(target_os = "linux")]
pub fn create_smart_monitor(device_id: &str, device_path: &str) -> Box<dyn SmartMonitor> {
    Box::new(LinuxSmartMonitor::new(device_id, device_path))
}

#[cfg(target_os = "windows")]
pub fn create_smart_monitor(device_id: &str, device_path: &str) -> Box<dyn SmartMonitor> {
    Box::new(WindowsSmartMonitor::new(device_id, device_path))
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn create_smart_monitor(device_id: &str, _device_path: &str) -> Box<dyn SmartMonitor> {
    Box::new(UnsupportedSmartMonitor {
        device_id: device_id.to_string(),
    })
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
struct UnsupportedSmartMonitor {
    device_id: String,
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
impl SmartMonitor for UnsupportedSmartMonitor {
    fn query(&self, _device_id: &str) -> Result<recoverx_core::modules::smart_monitor::SmartReport> {
        Err(recoverx_core::error::RecoverxError::Unsupported(
            "SMART queries are supported on Windows and Linux only".to_string(),
        ))
    }
}
