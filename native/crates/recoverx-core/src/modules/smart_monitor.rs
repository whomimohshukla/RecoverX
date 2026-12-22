use serde::{Deserialize, Serialize};

use crate::error::Result;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SmartAttribute {
    pub id: u8,
    pub name: String,
    pub raw_value: u64,
    pub worst: u8,
    pub threshold: u8,
    pub failing: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SmartHealth {
    Healthy,
    Warning,
    Failing,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SmartReport {
    pub device_id: String,
    pub health: SmartHealth,
    pub temperature_celsius: Option<u16>,
    pub power_on_hours: Option<u64>,
    pub attributes: Vec<SmartAttribute>,
    pub note: Option<String>,
}

/// Read-only SMART/health query. Must never issue self-test or repair commands
/// without explicit future user action.
pub trait SmartMonitor: Send + Sync {
    fn query(&self, device_id: &str) -> Result<SmartReport>;
}
