use crate::SpectrumRow;
use crate::controller::ROW_BACKLOG;
use crate::stream::{FrameFlags, Tap};
use crate::windower::Windower;
use crate::worker_meter::WorkerMeter;
use crossbeam_channel::RecvTimeoutError;
use hugin_buf::SharedBufferPool;
use hugin_dsp::spectrum::{Analyzer, Window};
use hugin_proto::{SpectrumConfig, WindowKind};
use hugin_types::StreamTime;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;
use tokio::sync::broadcast;
use tracing::error;

/// Row buffers beyond those that can sit in the broadcast queue: one being
/// filled and one in the hands of each of a few connections.
const POOL_MARGIN: usize = 6;

/// The thread that turns wideband IQ into spectrum rows. Dropping the handle
/// stops it.
pub(crate) struct SpectrumWorker {
    meter: Arc<WorkerMeter>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl SpectrumWorker {
    pub(crate) fn spawn(
        tap: Tap,
        config: SpectrumConfig,
        rows: broadcast::Sender<Arc<SpectrumRow>>,
    ) -> SpectrumWorker {
        let stop = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&stop);
        let meter = WorkerMeter::new(Arc::clone(&tap.dropped));
        let worker_meter = Arc::clone(&meter);
        let thread = thread::Builder::new()
            .name("hugin-spectrum".into())
            .spawn(move || run(tap, config, rows, stop_flag, &worker_meter))
            .expect("failed to spawn the spectrum thread");
        SpectrumWorker {
            meter,
            stop,
            thread: Some(thread),
        }
    }

    /// Lets the thread work through what is queued for it and end, once
    /// the stream has been closed. Dropping the handle instead stops it at
    /// once.
    pub(crate) fn finish(mut self) {
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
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
}

impl Drop for SpectrumWorker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn window(kind: WindowKind) -> Window {
    match kind {
        WindowKind::Hann => Window::Hann,
        WindowKind::Hamming => Window::Hamming,
        WindowKind::BlackmanHarris => Window::BlackmanHarris,
    }
}

/// What depends on the sample rate; rebuilt if it changes.
struct ForRate {
    rate: f64,
    /// Samples between rows.
    hop: usize,
    windower: Windower,
    analyzer: Analyzer,
}

fn run(
    tap: Tap,
    config: SpectrumConfig,
    rows: broadcast::Sender<Arc<SpectrumRow>>,
    stop: Arc<AtomicBool>,
    meter: &WorkerMeter,
) {
    let size = config.fft_size as usize;
    let pool = SharedBufferPool::<f32>::new(ROW_BACKLOG + POOL_MARGIN, size);
    let mut for_rate: Option<ForRate> = None;
    let mut epoch = None;
    let mut discontinuity = true;

    while !stop.load(Ordering::Relaxed) {
        let frame = match tap.receiver().recv_timeout(Duration::from_millis(100)) {
            Ok(frame) => frame,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        let _work = meter.work();
        let rate = frame.sample_rate;

        if for_rate.as_ref().is_none_or(|state| state.rate != rate) {
            // The row rate is fixed as a number of samples between rows.
            let hop = (rate / config.rows_per_s as f64).round().max(1.0) as usize;
            let windower = match Windower::new(size, hop) {
                Ok(windower) => windower,
                Err(err) => {
                    error!(%err, size, "could not set up the spectrum's sample buffer");
                    return;
                }
            };
            let analyzer = Analyzer::new(size, window(config.window));
            for_rate = Some(ForRate {
                rate,
                hop,
                windower,
                analyzer,
            });
            epoch = None;
        }
        let ForRate {
            hop,
            windower,
            analyzer,
            ..
        } = for_rate.as_mut().expect("just set");

        // Never transform a window that spans a gap or a retune.
        let contiguous = frame.seq == windower.position()
            && !frame.flags.contains(FrameFlags::DISCONTINUITY)
            && epoch == Some(frame.epoch);
        if !contiguous {
            windower.restart(frame.seq);
            epoch = Some(frame.epoch);
            discontinuity = true;
        }

        let dur_us = (*hop as f64 * 1e6 / rate) as u32;
        windower.push(frame.samples(), |start, samples| {
            // Nobody is watching: the window is kept filled, so that the
            // first row asked for is a whole one, but nothing is worked out.
            if rows.receiver_count() == 0 {
                discontinuity = true;
                return;
            }
            // With every buffer still in the hands of slow clients, the row
            // is skipped rather than waited for.
            let Some(mut power) = pool.try_get() else {
                discontinuity = true;
                return;
            };
            analyzer.process(samples, &mut power);
            // An error only means that no client is connected.
            let _ = rows.send(Arc::new(SpectrumRow {
                t: StreamTime::from_samples(start, rate),
                dur_us,
                center_hz: frame.center_hz,
                sample_rate: rate,
                discontinuity,
                power: power.freeze(),
            }));
            discontinuity = false;
        });
    }
}
