use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ParamFlags {
    /// Shown but not settable.
    pub read_only: bool,
    /// May be changed while the stream is running.
    pub live: bool,
    /// Hidden unless the client shows advanced settings.
    pub advanced: bool,
}
