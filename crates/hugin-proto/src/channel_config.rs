use serde::{Deserialize, Serialize};

/// What a client supplies to create a channel.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChannelConfig {
    /// Absolute frequency in Hz.
    pub freq_hz: f64,
    /// Demodulator plugin id, e.g. `"hugin.demod.usb"`.
    pub demod: String,
}
