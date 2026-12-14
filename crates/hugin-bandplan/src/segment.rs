use serde::{Deserialize, Serialize};

/// A part of a band with a use of its own, such as the CW end of an
/// amateur band.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Segment {
    pub name: String,
    #[serde(rename = "lo")]
    pub lo_hz: f64,
    #[serde(rename = "hi")]
    pub hi_hz: f64,
    /// The mode usually heard here: a hint for the user, never applied
    /// by itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
}

impl Segment {
    pub fn contains(&self, freq_hz: f64) -> bool {
        self.lo_hz <= freq_hz && freq_hz < self.hi_hz
    }
}
