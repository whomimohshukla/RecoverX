use serde::{Deserialize, Serialize};

use crate::device::{Device, Platform};

pub const PROTOCOL_VERSION: u32 = 1;
pub const ENGINE_NAME: &str = "RecoverX Native Engine";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineCapabilities {
    pub device_discovery: bool,
    pub read_only_block_access: bool,
    pub filesystem_metadata: bool,
    pub quick_scan: bool,
    pub deep_scan: bool,
    pub signature_scan: bool,
    pub recovery_export: bool,
    pub disk_imaging: bool,
    pub smart_monitor: bool,
}

impl EngineCapabilities {
    /// Capability map reflects the native modules that are actually wired.
    pub fn foundation() -> Self {
        Self {
            device_discovery: true,
            read_only_block_access: true,
            filesystem_metadata: true,
            quick_scan: true,
            deep_scan: true,
            signature_scan: true,
            recovery_export: true,
            disk_imaging: true,
            smart_monitor: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineInfo {
    pub name: String,
    pub version: String,
    pub protocol_version: u32,
    pub platform: Platform,
    pub arch: String,
    pub elevated: bool,
    pub capabilities: EngineCapabilities,
}

impl EngineInfo {
    pub fn current(elevated: bool) -> Self {
        Self {
            name: ENGINE_NAME.to_string(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            protocol_version: PROTOCOL_VERSION,
            platform: Platform::current(),
            arch: std::env::consts::ARCH.to_string(),
            elevated,
            capabilities: EngineCapabilities::foundation(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceListResponse {
    pub devices: Vec<Device>,
    pub platform: Platform,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceGetParams {
    pub id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineRequest {
    pub id: String,
    pub method: String,
    #[serde(default)]
    pub params: serde_json::Value,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engine_info_uses_contract_field_names() {
        let info = EngineInfo::current(false);
        let json = serde_json::to_value(&info).unwrap();
        assert_eq!(json["protocolVersion"], PROTOCOL_VERSION);
        assert_eq!(json["capabilities"]["deviceDiscovery"], true);
        assert_eq!(json["capabilities"]["quickScan"], true);
    }
}
