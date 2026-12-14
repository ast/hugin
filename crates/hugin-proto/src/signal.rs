use serde::{Deserialize, Serialize};

/// A stretch of spectrum the engine found standing out of the noise.
/// It says that something is there, not what it is.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Signal {
    /// Where it begins and ends, in Hz.
    pub lo_hz: f64,
    pub hi_hz: f64,
    /// Where it is strongest, in Hz: the carrier, if it has one.
    pub peak_hz: f64,
    /// How strong it is there, in dBFS.
    pub peak_dbfs: f32,
    /// How far that is over the noise floor, in dB.
    pub snr_db: f32,
}

impl Signal {
    pub fn width_hz(&self) -> f64 {
        self.hi_hz - self.lo_hz
    }
}
