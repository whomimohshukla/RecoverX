use serde::{Deserialize, Serialize};

use crate::cancel::ScanControl;
use crate::error::Result;
use crate::modules::block_reader::BlockReader;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScanStage {
    Initializing,
    LocatingFileSystem,
    ParsingFileSystem,
    EnumeratingEntries,
    CarvingSignatures,
    Imaging,
    Verifying,
    Exporting,
    Completed,
    Cancelled,
}

/// Real measured progress only — never synthesized or time-based.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanProgress {
    pub stage: ScanStage,
    pub bytes_processed: u64,
    pub total_bytes: u64,
    pub files_found: u64,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileKind {
    Document,
    Image,
    Video,
    Audio,
    Archive,
    Other,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Recoverability {
    Excellent,
    Good,
    Partial,
    Overwritten,
}

/// A contiguous physical byte range that backs (part of) a file payload.
/// Offsets are relative to the reader that performed the scan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileExtent {
    pub offset_bytes: u64,
    pub length_bytes: u64,
    /// Sparse hole: the exporter writes zero bytes instead of reading source.
    #[serde(skip, default)]
    pub sparse: bool,
}

/// Metadata for a file discovered by a scan. No payload is fabricated: `id`
/// refers to the native engine's in-memory scan session.
///
/// `extents` and `inline_data` describe where the real payload lives. They
/// are kept inside the native engine process and are intentionally omitted
/// from IPC responses; preview/export look them up by file id server-side.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoverableFile {
    pub id: String,
    pub name: String,
    pub original_path: Option<String>,
    pub size_bytes: u64,
    pub kind: FileKind,
    pub recoverability: Recoverability,
    pub source_offset: Option<u64>,
    pub deleted: bool,
    pub preview_available: bool,
    #[serde(skip)]
    pub extents: Vec<FileExtent>,
    #[serde(skip)]
    pub inline_data: Option<Vec<u8>>,
}

impl RecoverableFile {
    pub fn new(
        id: String,
        name: String,
        original_path: Option<String>,
        size_bytes: u64,
        kind: FileKind,
        recoverability: Recoverability,
        deleted: bool,
    ) -> Self {
        Self {
            id,
            name,
            original_path,
            size_bytes,
            kind,
            recoverability,
            source_offset: None,
            deleted,
            preview_available: false,
            extents: Vec::new(),
            inline_data: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanOptions {
    pub device_id: String,
    pub partition_id: Option<String>,
    pub start_offset_bytes: Option<u64>,
    pub length_bytes: Option<u64>,
    pub include_directories: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanResult {
    pub scan_id: String,
    pub device_id: String,
    pub files: Vec<RecoverableFile>,
    pub cancelled: bool,
    pub bytes_scanned: u64,
    pub elapsed_ms: u64,
}

/// Fast metadata-based scan (MFT, ext4 journal/directory entries, FAT/exFAT
/// directory tables). Implementations must be read-only and respect ScanControl.
pub trait QuickScanner: Send + Sync {
    fn scan(
        &self,
        reader: &mut dyn BlockReader,
        options: &ScanOptions,
        control: &dyn ScanControl,
    ) -> Result<ScanResult>;
}
