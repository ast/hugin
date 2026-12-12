use serde::{Deserialize, Serialize};

/// The client's first frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hello {
    /// Shown to other clients and in engine logs, e.g. `"hugin-gtk"`.
    pub client_name: String,
}
