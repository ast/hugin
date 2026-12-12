use crate::{ChannelState, DeviceState, SpectrumConfig};
use serde::{Deserialize, Serialize};

/// Everything a client needs to mirror the engine. Sent whole at handshake,
/// then kept current by `StateChange`s.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct EngineState {
    pub device: Option<DeviceState>,
    pub spectrum: SpectrumConfig,
    pub channels: Vec<ChannelState>,
}
