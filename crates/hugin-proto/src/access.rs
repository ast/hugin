use serde::{Deserialize, Serialize};
use std::fmt;

/// What a client may do at an engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Access {
    /// Everything: its commands change the engine's state.
    Control,
    /// Subscribe to what the engine has, and ask how it is doing. Its
    /// commands are refused.
    Listen,
}

impl fmt::Display for Access {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Access::Control => "control",
            Access::Listen => "listen",
        })
    }
}
