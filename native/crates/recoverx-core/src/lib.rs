//! RecoverX native engine domain contracts.
//!
//! This crate is platform agnostic. It defines the shared device model,
//! structured errors, recovery-safety helpers and the typed interfaces for
//! every native engine module. Windows and Linux implementations live in
//! `recoverx-platform` and plug into these traits.

pub mod cancel;
pub mod device;
pub mod error;
pub mod modules;
pub mod protocol;
pub mod safety;
pub mod traits;

pub use cancel::ScanControl;
pub use device::{
    AccessState, Device, DeviceKind, FileSystemInfo, PartitionInfo, Platform,
};
pub use error::{EngineErrorPayload, RecoverxError, Result};
pub use protocol::{
    DeviceGetParams, DeviceListResponse, EngineCapabilities, EngineInfo, PROTOCOL_VERSION,
};
