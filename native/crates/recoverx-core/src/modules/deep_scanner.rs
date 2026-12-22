use crate::cancel::ScanControl;
use crate::error::Result;
use crate::modules::block_reader::BlockReader;
use crate::modules::quick_scanner::{ScanOptions, ScanResult};

/// Exhaustive read-only scan of a partition/filesystem for deleted and
/// orphaned metadata structures. Runs in bounded buffers and reports measured
/// progress through `ScanControl`.
pub trait DeepScanner: Send + Sync {
    fn scan(
        &self,
        reader: &mut dyn BlockReader,
        options: &ScanOptions,
        control: &dyn ScanControl,
    ) -> Result<ScanResult>;
}
