use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Error)]
pub enum PluginError {
    #[error("unknown parameter '{0}'")]
    UnknownParam(String),
    #[error("invalid value for parameter '{id}': {reason}")]
    InvalidValue { id: String, reason: String },
}
