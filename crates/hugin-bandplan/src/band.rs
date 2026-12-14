use crate::{Kind, Segment};
use serde::{Deserialize, Serialize};

/// A range of frequencies with a name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Band {
    pub name: String,
    #[serde(rename = "lo")]
    pub lo_hz: f64,
    #[serde(rename = "hi")]
    pub hi_hz: f64,
    #[serde(default)]
    pub kind: Kind,
    #[serde(default, rename = "segment", skip_serializing_if = "Vec::is_empty")]
    pub segments: Vec<Segment>,
}

impl Band {
    pub fn contains(&self, freq_hz: f64) -> bool {
        self.lo_hz <= freq_hz && freq_hz < self.hi_hz
    }

    pub fn width_hz(&self) -> f64 {
        self.hi_hz - self.lo_hz
    }

    /// The segment a frequency is in, if the band has one there.
    pub fn segment_at(&self, freq_hz: f64) -> Option<&Segment> {
        self.segments
            .iter()
            .find(|segment| segment.contains(freq_hz))
    }
}
