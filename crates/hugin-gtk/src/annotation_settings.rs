use serde::{Deserialize, Serialize};

/// What of the band plan is shown on the display, and for which part of
/// the world.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AnnotationSettings {
    /// The strip of bands along the bottom of the plot.
    pub bands: bool,
    /// The names of known frequencies.
    pub labels: bool,
    /// ITU region, 1 to 3, whose band plan is used.
    pub region: u8,
}

impl Default for AnnotationSettings {
    fn default() -> Self {
        AnnotationSettings {
            bands: true,
            labels: true,
            region: 1,
        }
    }
}

impl AnnotationSettings {
    /// The settings with the region made one there is.
    pub fn normalized(mut self) -> Self {
        if !(1..=3).contains(&self.region) {
            self.region = 1;
        }
        self
    }
}
