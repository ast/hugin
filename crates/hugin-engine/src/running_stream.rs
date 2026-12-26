use crate::SpectrumRow;
use crate::spectrum_worker::SpectrumWorker;
use crate::stream::{EngineSink, FanOut, FlowMode, SourceState};
use crossbeam_channel::Receiver;
use hugin_device::SourceEvent;
use hugin_proto::SpectrumConfig;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::broadcast;

/// How much of the stream the spectrum thread may have waiting. One frame
/// too many restarts its window, which then takes a whole FFT length to fill
/// again, so this is generous: it has to cover the longest transform and a
/// thread that is not scheduled for a while.
const SPECTRUM_QUEUE_S: f64 = 0.25;

/// A real-time receiver that delivers nothing for this long is taken to be
/// gone.
const STALL_TIMEOUT: Duration = Duration::from_secs(2);

/// Everything that exists only while the receiver is streaming.
pub(crate) struct RunningStream {
    pub(crate) fan_out: Arc<FanOut>,
    pub(crate) state: Arc<SourceState>,
    /// What the receiver backend reports besides samples.
    pub(crate) events: Receiver<SourceEvent>,
    pub(crate) spectrum: SpectrumWorker,
    pub(crate) flow: FlowMode,
    /// Samples delivered and lost when the watchdog last saw them move, and
    /// when that was.
    seen_samples: u64,
    seen_at: Instant,
}

impl RunningStream {
    /// The stream of a receiver at this centre and rate, with its spectrum
    /// thread, and the sink the receiver is to fill. `realtime` is whether
    /// the receiver delivers by the clock, and so may lose samples.
    pub(crate) fn new(
        center_hz: f64,
        rate: f64,
        realtime: bool,
        spectrum: SpectrumConfig,
        rows: broadcast::Sender<Arc<SpectrumRow>>,
    ) -> (RunningStream, EngineSink) {
        // Blocks of 3 to 6 ms: short enough for prompt retunes, long enough
        // to keep the per-block overhead negligible.
        let block_len = ((rate / 200.0) as usize)
            .next_power_of_two()
            .clamp(4096, 1 << 16);
        let flow = if realtime {
            FlowMode::Realtime
        } else {
            FlowMode::Lossless
        };
        let fan_out = FanOut::new(block_len);
        let state = Arc::new(SourceState::new(center_hz, rate));
        let (event_tx, events) = crossbeam_channel::unbounded();
        let sink = EngineSink::new(Arc::clone(&fan_out), Arc::clone(&state), flow, event_tx);
        let stream = RunningStream {
            spectrum: spectrum_worker(&fan_out, rate, spectrum, rows),
            fan_out,
            state,
            events,
            flow,
            seen_samples: 0,
            seen_at: Instant::now(),
        };
        (stream, sink)
    }

    /// Replaces the spectrum thread by one with other settings. The stream
    /// itself is undisturbed.
    pub(crate) fn set_spectrum(
        &mut self,
        config: SpectrumConfig,
        rows: broadcast::Sender<Arc<SpectrumRow>>,
    ) {
        self.spectrum = spectrum_worker(&self.fan_out, self.state.sample_rate(), config, rows);
    }

    /// Centre frequency and sample rate.
    pub(crate) fn band(&self) -> (f64, f64) {
        (self.state.center_hz(), self.state.sample_rate())
    }

    /// Why the receiver is taken to be gone, if it is: it says it no longer
    /// streams, or it delivers by the clock and has delivered nothing for
    /// `STALL_TIMEOUT`. Asked by the watchdog, at its own pace.
    pub(crate) fn stalled(&mut self, streaming: bool) -> Option<String> {
        let seen = self.state.delivered_samples() + self.state.lost_samples();
        if !streaming {
            Some("the receiver stopped streaming".to_string())
        } else if seen != self.seen_samples || self.flow != FlowMode::Realtime {
            self.seen_samples = seen;
            self.seen_at = Instant::now();
            None
        } else if self.seen_at.elapsed() >= STALL_TIMEOUT {
            Some(format!(
                "no samples for {} s",
                self.seen_at.elapsed().as_secs()
            ))
        } else {
            None
        }
    }
}

/// A spectrum thread on a tap of its own, `SPECTRUM_QUEUE_S` long.
fn spectrum_worker(
    fan_out: &Arc<FanOut>,
    rate: f64,
    config: SpectrumConfig,
    rows: broadcast::Sender<Arc<SpectrumRow>>,
) -> SpectrumWorker {
    let block_len = fan_out.pool().buffer_len();
    let queue = ((SPECTRUM_QUEUE_S * rate / block_len as f64).ceil() as usize).max(8);
    SpectrumWorker::spawn(fan_out.add_tap(queue), config, rows)
}
