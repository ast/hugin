use crate::Welcome;
use serde::{Deserialize, Serialize};

/// The engine's answer to `Hello`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ServerHello {
    Welcome(Box<Welcome>),
    Reject { reason: String },
}
