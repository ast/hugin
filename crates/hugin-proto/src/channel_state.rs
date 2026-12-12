use crate::ChannelStatus;
use hugin_types::{ChannelId, ParamDesc, ParamValue};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChannelState {
    pub id: ChannelId,
    /// Absolute frequency in Hz.
    pub freq_hz: f64,
    /// Demodulator plugin id.
    pub demod: String,
    /// Passband edges in Hz relative to `freq_hz`.
    pub passband: (f32, f32),
    pub status: ChannelStatus,
    /// The demodulator's settings and their current values.
    pub params: Vec<(ParamDesc, ParamValue)>,
}
