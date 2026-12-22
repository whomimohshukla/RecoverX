//! Read-only recovery engine: partition/filesystem scanning, file carving,
//! verified export, and forensic disk imaging.

pub mod carver;
pub mod exfat;
pub mod exporter;
pub mod ext;
pub mod fat;
pub mod filesystem;
pub mod imager;
pub mod ntfs;
pub mod partition;
pub mod scan;
pub mod util;

pub use carver::{carve_detailed, carve_signatures, CarveOutcome, MagicCarver};
pub use exporter::{read_file_prefix, SafeRecoveryExporter};
pub use filesystem::{detect_filesystem_at, FsKind, OnDiskFileSystemDetector};
pub use imager::ReadOnlyDiskImager;
pub use partition::MbrGptScanner;
pub use scan::{DeepScannerImpl, QuickScannerImpl};
