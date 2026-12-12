use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Error)]
pub enum DeviceError {
    #[error("no such device: {0}")]
    NotFound(String),
    #[error("invalid device argument '{key}': {reason}")]
    InvalidArg { key: String, reason: String },
    #[error("unknown parameter '{0}'")]
    UnknownParam(String),
    #[error("invalid value for parameter '{id}': {reason}")]
    InvalidValue { id: String, reason: String },
    #[error("not supported by this device: {0}")]
    Unsupported(String),
    #[error("the device is streaming")]
    Streaming,
    #[error("the device is not streaming")]
    NotStreaming,
    #[error("device error: {0}")]
    Backend(String),
}
