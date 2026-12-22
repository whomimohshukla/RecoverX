use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::cancel::ScanControl;
use crate::error::Result;
use crate::modules::block_reader::BlockReader;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageOptions {
    /// Destination image file, validated to be outside the source device.
    pub destination: PathBuf,
    pub block_size: u32,
    pub verify_after_write: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageProgress {
    pub bytes_written: u64,
    pub total_bytes: u64,
    pub bad_sectors: u64,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageReport {
    pub destination: PathBuf,
    pub bytes_written: u64,
    pub bad_sectors: u64,
    pub map_file: Option<PathBuf>,
    pub verified: bool,
    pub cancelled: bool,
}

/// Forensically safe, read-only source imaging for damaged or failing drives.
pub trait DiskImager: Send + Sync {
    fn image(
        &self,
        reader: &mut dyn BlockReader,
        options: &ImageOptions,
        control: &dyn ScanControl,
    ) -> Result<ImageReport>;
}
