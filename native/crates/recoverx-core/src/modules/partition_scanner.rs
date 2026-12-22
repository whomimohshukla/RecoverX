use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::modules::block_reader::BlockReader;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PartitionScheme {
    Mbr,
    Gpt,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartitionEntry {
    pub number: u32,
    pub offset_bytes: u64,
    pub size_bytes: u64,
    pub type_id: String,
    pub name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartitionTable {
    pub scheme: PartitionScheme,
    pub entries: Vec<PartitionEntry>,
}

/// Reads MBR/GPT partition tables through a read-only block reader.
pub trait PartitionScanner: Send + Sync {
    fn scan(&self, reader: &mut dyn BlockReader) -> Result<PartitionTable>;
}
