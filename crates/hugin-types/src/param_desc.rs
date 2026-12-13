use crate::{ParamFlags, ParamKind, ParamRole, ParamValue};
use serde::{Deserialize, Serialize};

/// Describes one setting of a device, demodulator or plugin, so that clients
/// can build a settings panel without knowing the owner.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParamDesc {
    pub id: String,
    pub label: String,
    /// Groups related parameters, e.g. `"gain"`.
    pub group: Option<String>,
    pub kind: ParamKind,
    pub default: ParamValue,
    pub unit: Option<String>,
    pub flags: ParamFlags,
    /// What the parameter means to a client that can do more with it than
    /// show a control, if anything.
    pub role: Option<ParamRole>,
}
