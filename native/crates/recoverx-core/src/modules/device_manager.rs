use crate::device::{Device, Platform};
use crate::error::Result;

/// Enumerates physical disks and their child volumes/partitions using
/// platform system interfaces. Implementations must never write to devices.
pub trait DeviceManager: Send + Sync {
    fn platform(&self) -> Platform;
    fn list_devices(&self) -> Result<Vec<Device>>;

    fn get_device(&self, id: &str) -> Result<Device> {
        self.list_devices()?
            .into_iter()
            .find(|device| device.id == id)
            .ok_or_else(|| crate::error::RecoverxError::DeviceNotFound(id.to_string()))
    }
}
