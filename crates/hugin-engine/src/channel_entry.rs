use crate::AudioPacket;
use crate::channel_chain::in_band;
use crate::channel_ctl::ChannelCtl;
use crate::channel_worker::ChannelWorker;
use crate::running_stream::RunningStream;
use hugin_plugin_api::{DemodEntry, Demodulator};
use hugin_proto::{ChannelState, ChannelStatus};
use hugin_types::{ChannelId, ParamValue};
use std::sync::Arc;
use tokio::sync::broadcast;
use tracing::warn;

/// Audio packets (20 ms each) a connection may fall behind by.
const AUDIO_BACKLOG: usize = 32;

/// Frames a channel thread may have waiting: about 100 ms.
const CHANNEL_QUEUE: usize = 20;

/// A channel as the controller keeps it. It exists whether or not the
/// receiver is streaming; its worker thread only while it is.
pub(crate) struct ChannelEntry {
    pub(crate) id: ChannelId,
    freq_hz: f64,
    demod_id: String,
    /// Holds the demodulator's settings. Never processes samples itself;
    /// the worker gets copies.
    demod: Box<dyn Demodulator>,
    /// IQ rate the demodulator wants.
    channel_rate: u32,
    pub(crate) audio: broadcast::Sender<Arc<AudioPacket>>,
    pub(crate) worker: Option<ChannelWorker>,
}

impl ChannelEntry {
    pub(crate) fn new(id: ChannelId, freq_hz: f64, demod: &DemodEntry) -> ChannelEntry {
        let (audio, _) = broadcast::channel(AUDIO_BACKLOG);
        ChannelEntry {
            id,
            freq_hz,
            demod_id: demod.info.id.to_string(),
            demod: (demod.create)(),
            channel_rate: demod.info.channel_rate,
            audio,
            worker: None,
        }
    }

    /// The channel as clients see it. `band` is the centre frequency and
    /// sample rate of the running stream, if there is one.
    pub(crate) fn state(&self, band: Option<(f64, f64)>) -> ChannelState {
        let status = match band {
            None => ChannelStatus::Idle,
            // Not running although the receiver is: the sample rate is too
            // low for it, or its thread failed.
            Some(_) if self.worker.is_none() => ChannelStatus::Idle,
            Some((center, rate)) if in_band(self.freq_hz, center, rate) => ChannelStatus::Active,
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

    /// Whether the stream's sample rate can carry the channel.
    fn fits(&self, stream: &RunningStream) -> bool {
        self.channel_rate as f64 <= stream.state.sample_rate()
    }

    /// Starts the channel's thread on a stream that can carry it. On one
    /// that cannot, the channel is left without a thread.
    pub(crate) fn start(&mut self, stream: &RunningStream) {
        if !self.fits(stream) {
            warn!(channel = %self.id, "the receiver's sample rate is too low for this channel");
            self.worker = None;
            return;
        }
        self.worker = Some(ChannelWorker::spawn(
            stream.fan_out.add_tap(CHANNEL_QUEUE),
            self.freq_hz,
            self.demod.clone_box(),
            self.channel_rate,
            self.audio.clone(),
        ));
    }

    pub(crate) fn set_freq(&mut self, freq_hz: f64) {
        self.freq_hz = freq_hz;
        self.tell(ChannelCtl::Freq(freq_hz));
    }

    /// Takes another demodulator, with its settings as they are to begin
    /// with. False if it is the one the channel has, which is then left as
    /// it is. `stream` is the running stream, if there is one: the other
    /// mode may be one its sample rate cannot carry, or the first it can.
    pub(crate) fn set_demod(&mut self, demod: &DemodEntry, stream: Option<&RunningStream>) -> bool {
        if self.demod_id == demod.info.id {
            return false;
        }
        self.demod = (demod.create)();
        self.demod_id = demod.info.id.to_string();
        self.channel_rate = demod.info.channel_rate;
        match stream {
            // The thread carries on, with a copy.
            Some(stream) if self.worker.is_some() && self.fits(stream) => {
                self.tell(ChannelCtl::Demod {
                    demod: self.demod.clone_box(),
                    channel_rate: self.channel_rate,
                });
            }
            Some(stream) => self.start(stream),
            None => {}
        }
        true
    }

    /// Changes a setting of the demodulator. The running one makes the
    /// same change, without a break in what is heard.
    pub(crate) fn set_param(&mut self, id: &str, value: &ParamValue) -> Result<(), String> {
        let accepted = self
            .demod
            .set_param(id, value)
            .map_err(|err| err.to_string())?;
        self.tell(ChannelCtl::Param {
            id: id.to_string(),
            value: accepted,
        });
        Ok(())
    }

    fn tell(&self, msg: ChannelCtl) {
        if let Some(worker) = &self.worker {
            worker.send(msg);
        }
    }
}
