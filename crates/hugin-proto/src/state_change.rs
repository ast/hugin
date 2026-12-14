use crate::{ChannelState, DeviceState, EngineState, SpectrumConfig};
use hugin_types::{ChannelId, Location};
use serde::{Deserialize, Serialize};

/// One change to `EngineState`. Carries the resulting value (for example the
/// frequency the device actually tuned to), not the command that caused it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum StateChange {
    /// The device was opened, closed (`None`) or changed a setting.
    Device(Option<DeviceState>),
    Spectrum(SpectrumConfig),
    ChannelAdded(ChannelState),
    ChannelChanged(ChannelState),
    ChannelRemoved(ChannelId),
    /// The receiver's place was set, or forgotten (`None`).
    Location(Option<Location>),
}

impl StateChange {
    /// Applies the change to a mirror of the engine state.
    pub fn apply(self, state: &mut EngineState) {
        match self {
            StateChange::Device(device) => state.device = device,
            StateChange::Spectrum(config) => state.spectrum = config,
            StateChange::ChannelAdded(channel) => state.channels.push(channel),
            StateChange::ChannelChanged(channel) => {
                if let Some(slot) = state.channels.iter_mut().find(|c| c.id == channel.id) {
                    *slot = channel;
                }
            }
            StateChange::ChannelRemoved(id) => state.channels.retain(|c| c.id != id),
            StateChange::Location(location) => state.location = location,
        }
    }
}
