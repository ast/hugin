use serde::{Deserialize, Serialize};

/// The type and range of a parameter; tells a client which control to build.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ParamKind {
    Bool,
    Int {
        min: i64,
        max: i64,
        step: i64,
    },
    Float {
        min: f64,
        max: f64,
        step: f64,
        log: bool,
    },
    /// `(value, label)` pairs; the value is sent as `ParamValue::Str`.
    Enum {
        options: Vec<(String, String)>,
    },
    Text {
        max_len: u16,
    },
    /// A button; setting it to any value triggers the action.
    Action,
}
