use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChannelStatus {
    /// Receiving.
    Active,
    /// The channel frequency is outside the device's current passband.
    OutOfBand,
    /// No device is streaming: none is open, or it is stopped or in
    /// standby.
    Idle,
}
