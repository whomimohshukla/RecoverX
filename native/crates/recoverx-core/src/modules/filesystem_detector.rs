use crate::device::FileSystemInfo;
use crate::error::Result;
use crate::modules::block_reader::BlockReader;

/// Detects a filesystem from on-disk metadata. Used when the OS does not
/// already report a filesystem (for example unmounted or damaged partitions).
pub trait FileSystemDetector: Send + Sync {
    fn detect(&self, reader: &mut dyn BlockReader) -> Result<Option<FileSystemInfo>>;
}
