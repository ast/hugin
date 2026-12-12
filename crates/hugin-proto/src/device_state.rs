use hugin_types::{ParamDesc, ParamValue};
use serde::{Deserialize, Serialize};

/// The open receiver and its current settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeviceState {
    pub driver: String,
    pub label: String,
    pub serial: Option<String>,
    pub center_hz: f64,
    pub sample_rate: f64,
    pub streaming: bool,
    /// Tunable ranges in Hz.
    pub freq_ranges: Vec<(f64, f64)>,
    /// Supported sample rates in Hz.
    pub sample_rates: Vec<f64>,
    /// Gain stages, AGC, attenuator and similar, with their current values.
    pub params: Vec<(ParamDesc, ParamValue)>,
}
