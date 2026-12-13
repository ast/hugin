use crate::AudioPacket;
use crate::channel_worker::ChannelWorker;
use hugin_plugin_api::Demodulator;
use hugin_proto::{ChannelState, ChannelStatus};
use hugin_types::ChannelId;
use std::sync::Arc;
use tokio::sync::broadcast;

/// A channel as the controller keeps it. It exists whether or not the
/// receiver is streaming; its worker thread only while it is.
pub(crate) struct ChannelEntry {
    pub(crate) id: ChannelId,
    pub(crate) freq_hz: f64,
    pub(crate) demod_id: String,
    /// Holds the demodulator's settings. Never processes samples itself;
    /// the worker gets copies.
    pub(crate) demod: Box<dyn Demodulator>,
    /// IQ rate the demodulator wants.
    pub(crate) channel_rate: u32,
    pub(crate) audio: broadcast::Sender<Arc<AudioPacket>>,
    pub(crate) worker: Option<ChannelWorker>,
}

impl ChannelEntry {
    /// The channel as clients see it. `band` is the centre frequency and
    /// sample rate of the running stream, if there is one.
    pub(crate) fn state(&self, band: Option<(f64, f64)>) -> ChannelState {
        let status = match band {
            None => ChannelStatus::Idle,
            // Not running although the receiver is: the sample rate is too
            // low for it, or its thread failed.
            Some(_) if self.worker.is_none() => ChannelStatus::Idle,
            Some((center, rate)) if (self.freq_hz - center).abs() < rate / 2.0 => {
                ChannelStatus::Active
            }
            Some(_) => ChannelStatus::OutOfBand,
        };
        ChannelState {
            id: self.id,
            freq_hz: self.freq_hz,
            demod: self.demod_id.clone(),
            passband: self.demod.passband(),
            status,
            params: self.demod.params(),
        }
    }
}
