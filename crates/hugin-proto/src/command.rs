use crate::{ChannelConfig, SpectrumConfig};
use hugin_types::{ChannelId, DeviceArgs, ParamValue};
use serde::{Deserialize, Serialize};

/// A request to change engine state. Commands set absolute values, never
/// relative ones, so that concurrent clients cannot compound each other.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Command {
    OpenDevice(DeviceArgs),
    CloseDevice,
    StartStream,
    StopStream,
    SetCenter(f64),
    SetSampleRate(f64),
    SetDeviceParam {
        id: String,
        value: ParamValue,
    },
    SetSpectrum(SpectrumConfig),
    CreateChannel(ChannelConfig),
    RemoveChannel(ChannelId),
    SetChannelFreq(ChannelId, f64),
    SetChannelDemod(ChannelId, String),
    SetChannelParam {
        channel: ChannelId,
        id: String,
        value: ParamValue,
    },
}
