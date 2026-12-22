use serde::{Deserialize, Serialize};

use crate::cancel::ScanControl;
use crate::error::Result;
use crate::modules::block_reader::BlockReader;
use crate::modules::quick_scanner::{RecoverableFile, ScanOptions};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CarvingMode {
    /// Stop at the next recognized file signature (fast, prone to overrun on
    /// fragmented files).
    Conservative,
    /// Validate file structure headers/lengths before accepting a candidate.
    Validated,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SignatureScanOptions {
    pub scan: ScanOptions,
    pub mode: CarvingMode,
    pub max_file_size_bytes: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CarvedFile {
    pub file: RecoverableFile,
    pub signature: String,
    pub end_offset: Option<u64>,
}

/// Magic-number file carving interface. Signatures are declarative patterns
/// matched against real bytes read from the source.
pub trait SignatureScanner: Send + Sync {
    fn carve(
        &self,
        reader: &mut dyn BlockReader,
        options: &SignatureScanOptions,
        control: &dyn ScanControl,
    ) -> Result<Vec<CarvedFile>>;
}
