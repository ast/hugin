use crate::ChannelLevel;
use serde::{Deserialize, Serialize};

/// Periodic engine health and signal levels.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Telemetry {
    /// Samples lost between the device and the engine since the stream started.
    pub lost_samples: u64,
    pub channels: Vec<ChannelLevel>,
}
