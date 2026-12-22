use serde::Serialize;
use serde_json::Value;
use thiserror::Error;

pub type Result<T> = std::result::Result<T, RecoverxError>;

/// Structured error payload sent over the NDJSON protocol and IPC bridge.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineErrorPayload {
    pub code: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<Value>,
    pub recoverable: bool,
}

/// Explicit, structured errors for every native operation.
#[derive(Debug, Error)]
pub enum RecoverxError {
    #[error("Administrator/root permission is required: {message}")]
    PermissionDenied { message: String },

    #[error("Device not found: {0}")]
    DeviceNotFound(String),

    #[error("Device disconnected or unavailable during read at offset {offset}: {message}")]
    DeviceDisconnected { offset: u64, message: String },

    #[error("Invalid argument: {0}")]
    InvalidArgument(String),

    #[error("Unsupported on this platform: {0}")]
    Unsupported(String),

    #[error("Not implemented in this engine stage: {0}")]
    NotImplemented(&'static str),

    #[error("Recovery destination rejected: {0}")]
    DestinationRejected(String),

    #[error("Operation cancelled: {0}")]
    Cancelled(String),

    #[error("Preview is not available: {0}")]
    PreviewUnavailable(String),

    #[error("{context}: {source}")]
    Io {
        context: String,
        #[source]
        source: std::io::Error,
    },

    #[error("Protocol error: {0}")]
    Protocol(String),

    #[error("Engine error: {0}")]
    Other(String),
}

impl RecoverxError {
    pub fn io(context: impl Into<String>, source: std::io::Error) -> Self {
        Self::Io { context: context.into(), source }
    }

    pub fn code(&self) -> &'static str {
        match self {
            Self::PermissionDenied { .. } => "PERMISSION_DENIED",
            Self::DeviceNotFound(_) => "DEVICE_NOT_FOUND",
            Self::DeviceDisconnected { .. } => "DEVICE_DISCONNECTED",
            Self::InvalidArgument(_) => "INVALID_ARGUMENT",
            Self::Unsupported(_) => "UNSUPPORTED",
            Self::NotImplemented(_) => "NOT_IMPLEMENTED",
            Self::DestinationRejected(_) => "DESTINATION_REJECTED",
            Self::Cancelled(_) => "OPERATION_CANCELLED",
            Self::PreviewUnavailable(_) => "PREVIEW_UNAVAILABLE",
            Self::Io { .. } => "IO_ERROR",
            Self::Protocol(_) => "PROTOCOL_ERROR",
            Self::Other(_) => "ENGINE_ERROR",
        }
    }

    pub fn recoverable(&self) -> bool {
        matches!(
            self,
            Self::DeviceDisconnected { .. }
                | Self::Io { .. }
                | Self::DeviceNotFound(_)
                | Self::Cancelled(_)
        )
    }

    pub fn to_payload(&self) -> EngineErrorPayload {
        EngineErrorPayload {
            code: self.code().to_string(),
            message: self.to_string(),
            details: None,
            recoverable: self.recoverable(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_are_structured_and_serializable() {
        let err = RecoverxError::PermissionDenied {
            message: "open /dev/sda".to_string(),
        };
        let payload = err.to_payload();
        assert_eq!(payload.code, "PERMISSION_DENIED");
        assert!(!payload.recoverable);
        let json = serde_json::to_value(&payload).unwrap();
        assert_eq!(json["code"], "PERMISSION_DENIED");
        assert!(json["message"].as_str().unwrap().contains("permission"));
    }

    #[test]
    fn read_errors_are_recoverable() {
        let err = RecoverxError::DeviceDisconnected {
            offset: 4096,
            message: "unexpected removal".to_string(),
        };
        assert!(err.to_payload().recoverable);
    }
}
