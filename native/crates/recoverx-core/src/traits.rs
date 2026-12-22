//! Re-exports of the common traits so platform code and workflows can import
//! them from one place.

pub use crate::modules::block_reader::{BlockReader, BlockReaderProvider};
pub use crate::modules::deep_scanner::DeepScanner;
pub use crate::modules::device_manager::DeviceManager;
pub use crate::modules::disk_imager::DiskImager;
pub use crate::modules::filesystem_detector::FileSystemDetector;
pub use crate::modules::partition_scanner::PartitionScanner;
pub use crate::modules::quick_scanner::QuickScanner;
pub use crate::modules::recovery_exporter::RecoveryExporter;
pub use crate::modules::signature_scanner::SignatureScanner;
pub use crate::modules::smart_monitor::SmartMonitor;
