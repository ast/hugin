use crate::AudioPacket;
use crate::stream::{FrameFlags, IqFrame, Tap};
use crate::worker_meter::WorkerMeter;
use crossbeam_channel::{Sender, select};
use hugin_dsp::{Agc, Ddc, Interpolator, Stage};
use hugin_plugin_api::Demodulator;
use hugin_types::{ParamValue, StreamTime};
use num_complex::Complex32;
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use tokio::sync::broadcast;
use tracing::{debug, warn};

/// What the controller tells a running channel.
pub(crate) enum ChannelCtl {
    /// New channel frequency, absolute Hz.
    Freq(f64),
    /// Another demodulator. What is heard starts afresh.
    Demod {
        demod: Box<dyn Demodulator>,
        channel_rate: u32,
    },
    /// A changed setting of the running demodulator, with the value the
    /// controller's copy accepted. What is heard carries on.
    Param { id: String, value: ParamValue },
}

/// The thread that turns wideband IQ into one channel's audio. Dropping the
/// handle stops it.
pub(crate) struct ChannelWorker {
    meter: Arc<WorkerMeter>,
    ctl: Option<Sender<ChannelCtl>>,
    thread: Option<JoinHandle<()>>,
}

impl ChannelWorker {
    pub(crate) fn spawn(
        tap: Tap,
        freq_hz: f64,
        demod: Box<dyn Demodulator>,
        channel_rate: u32,
        audio: broadcast::Sender<Arc<AudioPacket>>,
    ) -> ChannelWorker {
        let (ctl, ctl_rx) = crossbeam_channel::unbounded();
        let meter = WorkerMeter::new(Arc::clone(&tap.dropped));
        let worker_meter = Arc::clone(&meter);
        let thread = thread::Builder::new()
            .name("hugin-channel".into())
            .spawn(move || {
                let mut chain = Chain::new(freq_hz, demod, channel_rate, audio);
                loop {
                    select! {
                        recv(tap.receiver()) -> frame => match frame {
                            Ok(frame) => {
                                let _work = worker_meter.work();
                                chain.on_frame(&frame);
                            }
                            // The stream ended.
                            Err(_) => break,
                        },
                        recv(ctl_rx) -> msg => match msg {
                            Ok(ChannelCtl::Freq(hz)) => chain.freq_hz = hz,
                            Ok(ChannelCtl::Demod { demod, channel_rate }) => {
                                chain.set_demod(demod, channel_rate)
                            }
                            Ok(ChannelCtl::Param { id, value }) => chain.set_param(&id, &value),
                            // The channel was removed.
                            Err(_) => break,
                        },
                    }
                }
            })
            .expect("failed to spawn a channel thread");
        ChannelWorker {
            meter,
            ctl: Some(ctl),
            thread: Some(thread),
        }
    }

    /// Whether the thread has ended, which while the stream runs it only
    /// does by failing.
    pub(crate) fn is_finished(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }

    /// What the thread costs.
    pub(crate) fn meter(&self) -> &WorkerMeter {
        &self.meter
    }

    pub(crate) fn send(&self, msg: ChannelCtl) {
        if let Some(ctl) = &self.ctl {
            let _ = ctl.send(msg);
        }
    }
}

impl Drop for ChannelWorker {
    fn drop(&mut self) {
        // Closing the control channel is the stop signal.
        self.ctl = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The DSP from wideband frames to audio packets.
struct Chain {
    freq_hz: f64,
    demod: Box<dyn Demodulator>,
    channel_rate: u32,
    audio: broadcast::Sender<Arc<AudioPacket>>,
    /// Built for the input rate of the first frame, rebuilt if it changes.
    ddc: Option<Ddc>,
    agc: Agc,
    interpolator: Interpolator,
    /// The `seq` the next frame has if it continues the previous one.
    next_seq: u64,
    iq: Vec<Complex32>,
    demodulated: Vec<f32>,
    /// 48 kHz audio waiting to fill a packet.
    pending: Vec<f32>,
    /// Stream time of the first sample in `pending`, in microseconds.
    clock_us: u64,
    /// The filters must be cleared before the next frame is processed.
    resync: bool,
    /// The next packet does not continue the previous one.
    discontinuity: bool,
    /// Samples of 48 kHz audio produced since the last fresh start, as far
    /// as the fade-in cares.
    faded_in: usize,
}

/// Length of the fade-in after a fresh start, in 48 kHz samples: 10 ms.
const FADE_IN: usize = 480;

impl Chain {
    fn new(
        freq_hz: f64,
        demod: Box<dyn Demodulator>,
        channel_rate: u32,
        audio: broadcast::Sender<Arc<AudioPacket>>,
    ) -> Chain {
        let audio_rate = demod.audio_rate();
        Chain {
            freq_hz,
            agc: Agc::new(audio_rate as f32),
            interpolator: Interpolator::new((AudioPacket::SAMPLE_RATE / audio_rate) as usize),
            demod,
            channel_rate,
            audio,
            ddc: None,
            next_seq: 0,
            iq: Vec::new(),
            demodulated: Vec::new(),
            pending: Vec::new(),
            clock_us: 0,
            resync: true,
            discontinuity: true,
            faded_in: 0,
        }
    }

    fn set_demod(&mut self, demod: Box<dyn Demodulator>, channel_rate: u32) {
        let audio_rate = demod.audio_rate();
        self.demod = demod;
        self.agc = Agc::new(audio_rate as f32);
        self.interpolator = Interpolator::new((AudioPacket::SAMPLE_RATE / audio_rate) as usize);
        if channel_rate != self.channel_rate {
            self.channel_rate = channel_rate;
            self.ddc = None;
        }
        self.resync = true;
    }

    /// Changes a setting of the running demodulator. Nothing is reset: the
    /// demodulator makes the change without a break in the audio.
    fn set_param(&mut self, id: &str, value: &ParamValue) {
        if let Err(err) = self.demod.set_param(id, value) {
            // The controller's copy accepted the same value.
            warn!(%err, "a running demodulator refused a setting");
        }
    }

    fn on_frame(&mut self, frame: &IqFrame) {
        let rate = frame.sample_rate;
        if self
            .ddc
            .as_ref()
            .is_none_or(|ddc| ddc.plan().input_rate != rate)
        {
            match Ddc::new(rate, self.channel_rate as f64) {
                Ok(ddc) => {
                    debug!(
                        input_rate = rate,
                        channel_rate = self.channel_rate,
                        stages = ddc.plan().halfband_stages,
                        mads = ddc.mads(),
                        "channel decimator built"
                    );
                    self.ddc = Some(ddc);
                }
                Err(err) => {
                    // The controller only starts channels the receiver's
                    // rate can carry, so this is not expected.
                    warn!(%err, "channel cannot run at this sample rate");
                    return;
                }
            }
            self.resync = true;
        }
        let ddc = self.ddc.as_mut().expect("just built");

        let offset = self.freq_hz - frame.center_hz;
        let in_band = offset.abs() < rate / 2.0;
        let contiguous =
            frame.seq == self.next_seq && !frame.flags.contains(FrameFlags::DISCONTINUITY);
        self.next_seq = frame.end_seq();
        if !in_band {
            // Nothing to hear; start afresh when the channel comes back.
            self.resync = true;
            return;
        }
        if !contiguous || self.resync {
            ddc.reset();
            self.demod.reset();
            self.agc.reset();
            self.interpolator.reset();
            self.pending.clear();
            self.clock_us = frame.time().as_micros();
            self.resync = false;
            self.discontinuity = true;
            self.faded_in = 0;
        }
        if ddc.offset() != offset {
            ddc.set_offset(offset);
        }

        self.iq.clear();
        ddc.process(frame.samples(), &mut self.iq);
        self.demodulated.clear();
        self.demod.process(&self.iq, &mut self.demodulated);
        let level_dbfs = self.demod.level().map(|power| 10.0 * power.log10());
        self.agc.process(&mut self.demodulated);
        let produced = self.pending.len();
        self.interpolator
            .process(&self.demodulated, &mut self.pending);
        // After a fresh start the filters fill from silence; a fade-in
        // keeps that from being heard as a click.
        for sample in &mut self.pending[produced..] {
            if self.faded_in >= FADE_IN {
                break;
            }
            let position = self.faded_in as f32 / FADE_IN as f32;
            *sample *= 0.5 - 0.5 * (std::f32::consts::PI * position).cos();
            self.faded_in += 1;
        }

        while self.pending.len() >= AudioPacket::SAMPLES {
            let samples: Vec<f32> = self.pending.drain(..AudioPacket::SAMPLES).collect();
            // An error only means that nobody is listening.
            let _ = self.audio.send(Arc::new(AudioPacket {
                t: StreamTime(self.clock_us),
                discontinuity: self.discontinuity,
                level_dbfs,
                samples,
            }));
            self.clock_us += AudioPacket::DURATION_US;
            self.discontinuity = false;
        }
    }
}
