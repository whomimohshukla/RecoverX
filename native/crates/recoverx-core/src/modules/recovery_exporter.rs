use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::modules::block_reader::BlockReader;
use crate::modules::quick_scanner::RecoverableFile;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryOptions {
    /// Must be validated by `safety::validate_destination` before use.
    pub destination: PathBuf,
    pub preserve_directory_structure: bool,
    pub overwrite_existing: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryItemReport {
    pub file_id: String,
    pub destination: PathBuf,
    pub bytes_written: u64,
    pub verified_sha256: Option<String>,
    pub success: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryReport {
    pub destination: PathBuf,
    pub requested: u64,
    pub recovered: u64,
    pub failed: u64,
    pub items: Vec<RecoveryItemReport>,
}

/// Copies recovered payloads from a read-only source reader into a verified
/// destination. Never writes to the source and never claims success for bytes
/// that were not actually written and verified.
pub trait RecoveryExporter: Send + Sync {
    fn export(
        &self,
        reader: &mut dyn BlockReader,
        files: &[RecoverableFile],
        options: &RecoveryOptions,
    ) -> Result<RecoveryReport>;
}
