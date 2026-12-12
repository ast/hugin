use crate::SpectrumRow;
use crate::stream::{FrameFlags, Tap};
use crossbeam_channel::RecvTimeoutError;
use hugin_dsp::spectrum::{Analyzer, Window};
use hugin_proto::{SpectrumConfig, WindowKind};
use hugin_types::StreamTime;
use num_complex::Complex32;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;
use tokio::sync::broadcast;

/// The thread that turns wideband IQ into spectrum rows. Dropping the handle
/// stops it.
pub(crate) struct SpectrumWorker {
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
        let thread = thread::Builder::new()
            .name("hugin-spectrum".into())
            .spawn(move || run(tap, config, rows, stop_flag))
            .expect("failed to spawn the spectrum thread");
        SpectrumWorker {
            stop,
            thread: Some(thread),
        }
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

fn run(
    tap: Tap,
    config: SpectrumConfig,
    rows: broadcast::Sender<Arc<SpectrumRow>>,
    stop: Arc<AtomicBool>,
) {
    let size = config.fft_size as usize;
    let mut analyzer: Option<(f64, Analyzer)> = None;

    // The most recent samples, ending just before sample `buf_end`.
    let mut buf: Vec<Complex32> = Vec::new();
    let mut buf_end: u64 = 0;
    // The next FFT window ends just before this sample.
    let mut next_end: u64 = 0;
    let mut geometry: Option<(u32, f64)> = None;
    let mut discontinuity = true;

    while !stop.load(Ordering::Relaxed) {
        let frame = match tap.receiver().recv_timeout(Duration::from_millis(100)) {
            Ok(frame) => frame,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        let rate = frame.sample_rate;

        // Never transform a window that spans a gap or a retune.
        let contiguous = frame.seq == buf_end
            && !frame.flags.contains(FrameFlags::DISCONTINUITY)
            && geometry == Some((frame.epoch, rate));
        if !contiguous {
            buf.clear();
            next_end = frame.seq + size as u64;
            geometry = Some((frame.epoch, rate));
            discontinuity = true;
        }
        buf.extend_from_slice(frame.samples());
        buf_end = frame.end_seq();

        if analyzer
            .as_ref()
            .is_none_or(|(for_rate, _)| *for_rate != rate)
        {
            analyzer = Some((
                rate,
                Analyzer::with_window(size, rate as f32, window(config.window)),
            ));
        }
        let (_, analyzer) = analyzer.as_mut().expect("just created");

        let hop = (rate / config.rows_per_s as f64).round().max(1.0) as u64;
        while next_end <= buf_end {
            let buf_start = buf_end - buf.len() as u64;
            let start = (next_end - size as u64 - buf_start) as usize;
            let mut db = vec![0.0; size];
            analyzer.process(&buf[start..start + size], &mut db);
            // An error only means that no client is connected.
            let _ = rows.send(Arc::new(SpectrumRow {
                t: StreamTime::from_samples(next_end - size as u64, rate),
                dur_us: (hop as f64 * 1e6 / rate) as u32,
                center_hz: frame.center_hz,
                sample_rate: rate,
                discontinuity,
                db,
            }));
            discontinuity = false;
            next_end += hop;
        }

        // Keep only what the next window needs.
        let buf_start = buf_end - buf.len() as u64;
        let keep_from = next_end.saturating_sub(size as u64);
        if keep_from > buf_start {
            let surplus = ((keep_from - buf_start) as usize).min(buf.len());
            buf.drain(..surplus);
        }
    }
}
