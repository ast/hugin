//! A change the user made, shown before the engine has answered.

use hugin_proto::{ChannelState, EngineState, SpectrumConfig};
use hugin_types::{ChannelId, ParamValue};

/// One value in the mirror of the engine's state, as a command of this
/// window sets it. What is shown must never lag behind what the user just
/// did, so the mirror is changed at once; this is the record of it, for
/// when the engine refuses or reports something older.
#[derive(Debug, Clone, PartialEq)]
pub enum Edit {
    ChannelFreq(ChannelId, f64),
    ChannelDemod(ChannelId, String),
    ChannelParam(ChannelId, String, ParamValue),
    DeviceParam(String, ParamValue),
    Spectrum(SpectrumConfig),
}

impl Edit {
    /// Whether both set the same thing, to whatever values.
    pub fn same_target(&self, other: &Edit) -> bool {
        match (self, other) {
            (Edit::ChannelFreq(a, _), Edit::ChannelFreq(b, _)) => a == b,
            (Edit::ChannelDemod(a, _), Edit::ChannelDemod(b, _)) => a == b,
            (Edit::ChannelParam(a, id_a, _), Edit::ChannelParam(b, id_b, _)) => {
                a == b && id_a == id_b
            }
            (Edit::DeviceParam(a, _), Edit::DeviceParam(b, _)) => a == b,
            (Edit::Spectrum(_), Edit::Spectrum(_)) => true,
            _ => false,
        }
    }

    /// The edit that would put back what `state` has now where this one
    /// sets something. `None` if what it sets is not there.
    pub fn current(&self, state: &EngineState) -> Option<Edit> {
        let channel = |id: &ChannelId| state.channels.iter().find(|channel| channel.id == *id);
        Some(match self {
            Edit::ChannelFreq(id, _) => Edit::ChannelFreq(*id, channel(id)?.freq_hz),
            Edit::ChannelDemod(id, _) => Edit::ChannelDemod(*id, channel(id)?.demod.clone()),
            Edit::ChannelParam(id, param, _) => {
                let (_, value) = channel(id)?
                    .params
                    .iter()
                    .find(|(desc, _)| desc.id == *param)?;
                Edit::ChannelParam(*id, param.clone(), value.clone())
            }
            Edit::DeviceParam(param, _) => {
                let (_, value) = state
                    .device
                    .as_ref()?
                    .params
                    .iter()
                    .find(|(desc, _)| desc.id == *param)?;
                Edit::DeviceParam(param.clone(), value.clone())
            }
            Edit::Spectrum(_) => Edit::Spectrum(state.spectrum),
        })
    }

    /// Sets the value in `state`, if what it belongs to is there.
    pub fn apply(&self, state: &mut EngineState) {
        fn channel<'a>(state: &'a mut EngineState, id: &ChannelId) -> Option<&'a mut ChannelState> {
            state.channels.iter_mut().find(|channel| channel.id == *id)
        }
        match self {
            Edit::ChannelFreq(id, hz) => {
                if let Some(channel) = channel(state, id) {
                    channel.freq_hz = *hz;
                }
            }
            Edit::ChannelDemod(id, demod) => {
                if let Some(channel) = channel(state, id) {
                    channel.demod = demod.clone();
                }
            }
            Edit::ChannelParam(id, param, value) => {
                if let Some(channel) = channel(state, id)
                    && let Some((_, current)) = channel
                        .params
                        .iter_mut()
                        .find(|(desc, _)| desc.id == *param)
                {
                    *current = value.clone();
                }
            }
            Edit::DeviceParam(param, value) => {
                if let Some(device) = state.device.as_mut()
                    && let Some((_, current)) =
                        device.params.iter_mut().find(|(desc, _)| desc.id == *param)
                {
                    *current = value.clone();
                }
            }
            Edit::Spectrum(config) => state.spectrum = *config,
        }
    }
}
