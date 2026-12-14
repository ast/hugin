use crate::Kind;
use serde::{Deserialize, Serialize};

/// A frequency with a name: a station, a calling frequency, a bookmark.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Station {
    #[serde(rename = "freq")]
    pub freq_hz: f64,
    pub name: String,
    /// The mode to receive it in, as a demodulator's name ("usb", "cw").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    #[serde(default)]
    pub kind: Kind,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
}
