use crate::AudioPacket;
use crate::stream::{FrameFlags, IqFrame};
use hugin_dsp::{Agc, Ddc, Interpolator, Stage};
use hugin_plugin_api::Demodulator;
use hugin_types::{ParamValue, StreamTime};
use num_complex::Complex32;
use std::sync::Arc;
use tokio::sync::broadcast;
use tracing::{debug, warn};

/// Length of the fade-in after a fresh start, in 48 kHz samples: 10 ms.
const FADE_IN: usize = 480;

/// Whether a frequency lies in the band a receiver delivers: what is shown
/// as a channel's status and what the channel makes audio of go by this.
pub(crate) fn in_band(freq_hz: f64, center_hz: f64, sample_rate: f64) -> bool {
    (freq_hz - center_hz).abs() < sample_rate / 2.0
}

/// The DSP from wideband frames to audio packets.
pub(crate) struct ChannelChain {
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

impl ChannelChain {
    pub(crate) fn new(
        freq_hz: f64,
        demod: Box<dyn Demodulator>,
        channel_rate: u32,
        audio: broadcast::Sender<Arc<AudioPacket>>,
    ) -> ChannelChain {
        let (agc, interpolator) = audio_stages(demod.as_ref());
        ChannelChain {
            freq_hz,
            agc,
            interpolator,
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

    /// Moves the channel to another frequency, absolute Hz.
    pub(crate) fn set_freq(&mut self, freq_hz: f64) {
        self.freq_hz = freq_hz;
    }

    /// Takes another demodulator. What is heard starts afresh.
    pub(crate) fn set_demod(&mut self, demod: Box<dyn Demodulator>, channel_rate: u32) {
        (self.agc, self.interpolator) = audio_stages(demod.as_ref());
        self.demod = demod;
        if channel_rate != self.channel_rate {
            self.channel_rate = channel_rate;
            self.ddc = None;
        }
        self.resync = true;
    }

    /// Changes a setting of the running demodulator. Nothing is reset: the
    /// demodulator makes the change without a break in the audio.
    pub(crate) fn set_param(&mut self, id: &str, value: &ParamValue) {
        if let Err(err) = self.demod.set_param(id, value) {
            // The controller's copy accepted the same value.
            warn!(%err, "a running demodulator refused a setting");
        }
    }

    /// Makes audio of a frame, and sends the packets it fills.
    pub(crate) fn on_frame(&mut self, frame: &IqFrame) {
        if !self.ensure_ddc(frame.sample_rate) {
            return;
        }
        let contiguous =
            frame.seq == self.next_seq && !frame.flags.contains(FrameFlags::DISCONTINUITY);
        self.next_seq = frame.end_seq();
        if !in_band(self.freq_hz, frame.center_hz, frame.sample_rate) {
            // Nothing to hear; start afresh when the channel comes back.
            self.resync = true;
            return;
        }
        if !contiguous || self.resync {
            self.restart(frame.time());
        }
        let level_dbfs = self.demodulate(frame);
        self.emit_packets(level_dbfs);
    }

    /// Sees to it that there is a decimator for this input rate. False if
    /// the rate cannot carry the channel.
    fn ensure_ddc(&mut self, rate: f64) -> bool {
        if self
            .ddc
            .as_ref()
            .is_some_and(|ddc| ddc.plan().input_rate == rate)
        {
            return true;
        }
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
                self.resync = true;
                true
            }
            Err(err) => {
                // The controller only runs channels the receiver's rate
                // can carry, so this is not expected.
                warn!(%err, "channel cannot run at this sample rate");
                false
            }
        }
    }

    /// Starts the chain afresh at a moment of the stream: nothing of what
    /// came before is in the filters or waits to be sent.
    fn restart(&mut self, at: StreamTime) {
        if let Some(ddc) = &mut self.ddc {
            ddc.reset();
        }
        self.demod.reset();
        self.agc.reset();
        self.interpolator.reset();
        self.pending.clear();
        self.clock_us = at.as_micros();
        self.resync = false;
        self.discontinuity = true;
        self.faded_in = 0;
    }

    /// Adds the frame's audio to what waits to be sent. Returns the level
    /// of the signal it was made from, in dBFS, if the demodulator tells.
    fn demodulate(&mut self, frame: &IqFrame) -> Option<f32> {
        let ddc = self.ddc.as_mut()?;
        let offset = self.freq_hz - frame.center_hz;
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
        self.fade_in(produced);
        level_dbfs
    }

    /// After a fresh start the filters fill from silence; a fade-in over
    /// the first of what is pending from `from` on keeps that from being
    /// heard as a click.
    fn fade_in(&mut self, from: usize) {
        for sample in &mut self.pending[from..] {
            if self.faded_in >= FADE_IN {
                break;
            }
            let position = self.faded_in as f32 / FADE_IN as f32;
            *sample *= 0.5 - 0.5 * (std::f32::consts::PI * position).cos();
            self.faded_in += 1;
        }
    }

    /// Sends every whole packet of what is pending, timed by the count of
    /// samples since the last fresh start.
    fn emit_packets(&mut self, level_dbfs: Option<f32>) {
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

/// The stages after a demodulator, for the audio rate it gives.
fn audio_stages(demod: &dyn Demodulator) -> (Agc, Interpolator) {
    let audio_rate = demod.audio_rate();
    (
        Agc::new(audio_rate as f32),
        Interpolator::new((AudioPacket::SAMPLE_RATE / audio_rate) as usize),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stream::{EngineSink, FanOut, FlowMode, SourceState, Tap};
    use hugin_device::IqSink;

    const BLOCK: usize = 4096;
    const CENTER: f64 = 7_100_000.0;
    const RATE: f64 = 768_000.0;
    /// Where the carrier is, and the channel unless a test moves it.
    const CARRIER: f64 = 7_150_000.0;

    /// A receiver's stream of a carrier, one block at a time, and the chain
    /// of an AM channel on it.
    struct Rig {
        sink: EngineSink,
        tap: Tap,
        chain: ChannelChain,
        packets: broadcast::Receiver<Arc<AudioPacket>>,
        /// Samples of the carrier made so far.
        made: u64,
    }

    impl Rig {
        fn new() -> Rig {
            let fan_out = FanOut::new(BLOCK);
            let tap = fan_out.add_tap(64);
            let state = Arc::new(SourceState::new(CENTER, RATE));
            let (events, _) = crossbeam_channel::unbounded();
            let sink = EngineSink::new(fan_out, state, FlowMode::Lossless, events);
            let registry = hugin_plugins::registry();
            let am = registry.demod("hugin.demod.am").unwrap();
            let (audio, packets) = broadcast::channel(256);
            let chain = ChannelChain::new(CARRIER, (am.create)(), am.info.channel_rate, audio);
            Rig {
                sink,
                tap,
                chain,
                packets,
                made: 0,
            }
        }

        /// Runs `frames` blocks through the chain, the first after `lost`
        /// samples that never came. Returns the time of the first.
        fn run(&mut self, frames: usize, lost: u64) -> StreamTime {
            let mut first = None;
            for index in 0..frames {
                let block: Vec<Complex32> = (0..BLOCK)
                    .map(|_| {
                        let turns = (CARRIER - CENTER) / RATE * self.made as f64;
                        self.made += 1;
                        let (im, re) = (std::f64::consts::TAU * turns.fract()).sin_cos();
                        Complex32::new(0.5 * re as f32, 0.5 * im as f32)
                    })
                    .collect();
                self.sink.push(&block, if index == 0 { lost } else { 0 });
                let frame = self.tap.try_recv().expect("a whole block is a frame");
                first.get_or_insert(frame.time());
                self.chain.on_frame(&frame);
            }
            first.expect("at least one frame")
        }

        fn packets(&mut self) -> Vec<Arc<AudioPacket>> {
            std::iter::from_fn(|| self.packets.try_recv().ok()).collect()
        }
    }

    #[test]
    fn packets_are_timed_by_the_count_of_samples() {
        let mut rig = Rig::new();
        let start = rig.run(60, 0);
        let packets = rig.packets();
        // 60 blocks are 320 ms: sixteen packets, less what the filters hold.
        assert!((14..=16).contains(&packets.len()), "{}", packets.len());
        for (index, packet) in packets.iter().enumerate() {
            let expected = start.as_micros() + index as u64 * AudioPacket::DURATION_US;
            assert_eq!(packet.t.as_micros(), expected);
            assert_eq!(packet.discontinuity, index == 0);
            assert_eq!(packet.samples.len(), AudioPacket::SAMPLES);
        }
        // A carrier of half scale in the channel's filter.
        let level = packets.last().unwrap().level_dbfs.unwrap();
        assert!((level + 6.0).abs() < 1.0, "{level} dBFS");
    }

    #[test]
    fn a_gap_in_the_stream_starts_the_audio_afresh() {
        let mut rig = Rig::new();
        rig.run(30, 0);
        let before = rig.packets();
        // Part of a packet is pending when the gap comes; it is not sent.
        let after_gap = rig.run(30, 100_000);
        let after = rig.packets();
        assert!(before.iter().skip(1).all(|packet| !packet.discontinuity));
        assert!(after[0].discontinuity);
        assert_eq!(after[0].t, after_gap);
        assert!(after[0].t.as_micros() > before.last().unwrap().t.as_micros() + 130_000);
        // It fades in from nothing.
        assert!(after[0].samples[0].abs() < 1e-3);
        assert!(after.iter().skip(1).all(|packet| !packet.discontinuity));
    }

    #[test]
    fn a_channel_out_of_the_band_is_silent_until_it_is_back() {
        let mut rig = Rig::new();
        rig.run(30, 0);
        rig.packets();
        rig.chain.set_freq(CENTER + RATE);
        rig.run(30, 0);
        assert!(rig.packets().is_empty());

        rig.chain.set_freq(CARRIER);
        let back = rig.run(30, 0);
        let packets = rig.packets();
        assert!(packets[0].discontinuity);
        assert_eq!(packets[0].t, back);
    }

    #[test]
    fn a_setting_changes_nothing_but_the_setting() {
        let mut rig = Rig::new();
        rig.run(30, 0);
        rig.packets();
        rig.chain.set_param("bandwidth", &ParamValue::Float(4000.0));
        rig.run(30, 0);
        assert!(rig.packets().iter().all(|packet| !packet.discontinuity));
    }

    #[test]
    fn the_band_ends_half_the_sample_rate_from_the_centre() {
        assert!(in_band(CENTER + 383_999.0, CENTER, RATE));
        assert!(in_band(CENTER - 383_999.0, CENTER, RATE));
        assert!(!in_band(CENTER + 384_000.0, CENTER, RATE));
    }
}
