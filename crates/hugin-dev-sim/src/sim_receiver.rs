use crate::{Generator, Scene};
use hugin_device::{Capabilities, DeviceError, IqSink, Receiver, SourceEvent};
use hugin_types::{DeviceArgs, ParamDesc, ParamFlags, ParamKind, ParamValue};
use std::str::FromStr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// The rates of an Airspy HF+, an RTL-SDR and an Airspy R2, so that the
/// engine can be loaded as each would load it.
const SAMPLE_RATES: [f64; 7] = [
    192_000.0,
    384_000.0,
    768_000.0,
    2_400_000.0,
    2_500_000.0,
    6_000_000.0,
    10_000_000.0,
];
const DEFAULT_RATE: f64 = 768_000.0;
const FREQ_RANGE: (f64, f64) = (0.0, 2e9);
const NOISE_RANGE: (f64, f64) = (-160.0, -20.0);
const NOISE_PARAM: &str = "noise";

/// Samples per block, about 5 ms at the default rate, like an Airspy HF+.
const BLOCK_LEN: usize = 4096;

/// Settings the generator thread reads while running.
#[derive(Debug)]
struct Live {
    center_bits: AtomicU64,
    noise_bits: AtomicU64,
    stop: AtomicBool,
}

/// A simulated receiver playing a `Scene`.
#[derive(Debug)]
pub struct SimReceiver {
    scene: Scene,
    sample_rate: f64,
    realtime: bool,
    limit: Option<u64>,
    seed: u64,
    live: Arc<Live>,
    thread: Option<JoinHandle<()>>,
}

impl SimReceiver {
    pub fn new(scene: Scene) -> SimReceiver {
        let noise = scene.noise_dbfs.unwrap_or(NOISE_RANGE.0);
        SimReceiver {
            scene,
            sample_rate: DEFAULT_RATE,
            realtime: true,
            limit: None,
            seed: 1,
            live: Arc::new(Live {
                center_bits: AtomicU64::new(Scene::DEFAULT_CENTER_HZ.to_bits()),
                noise_bits: AtomicU64::new(noise.to_bits()),
                stop: AtomicBool::new(false),
            }),
            thread: None,
        }
    }

    /// See `SimDriver` for the arguments.
    pub fn from_args(scene: Scene, args: &DeviceArgs) -> Result<SimReceiver, DeviceError> {
        let mut receiver = SimReceiver::new(scene);
        for (key, value) in &args.args {
            match key.as_str() {
                "rate" => {
                    receiver.set_sample_rate(parse(key, value)?)?;
                }
                "center" => {
                    receiver.set_center(parse(key, value)?)?;
                }
                "realtime" => receiver.realtime = parse(key, value)?,
                "samples" => receiver.limit = Some(parse(key, value)?),
                "seed" => receiver.seed = parse(key, value)?,
                _ => {
                    return Err(DeviceError::InvalidArg {
                        key: key.clone(),
                        reason: "unknown argument".into(),
                    });
                }
            }
        }
        Ok(receiver)
    }

    /// Stops after this many samples and reports `EndOfStream`.
    pub fn with_limit(mut self, samples: u64) -> Self {
        self.limit = Some(samples);
        self
    }

    /// `false` delivers as fast as the sink accepts instead of at the sample
    /// rate.
    pub fn with_realtime(mut self, realtime: bool) -> Self {
        self.realtime = realtime;
        self
    }

    fn noise_dbfs(&self) -> f64 {
        f64::from_bits(self.live.noise_bits.load(Ordering::Relaxed))
    }
}

fn parse<T: FromStr>(key: &str, value: &str) -> Result<T, DeviceError> {
    value.parse().map_err(|_| DeviceError::InvalidArg {
        key: key.to_string(),
        reason: format!("cannot parse '{value}'"),
    })
}

impl Receiver for SimReceiver {
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            freq_ranges: vec![FREQ_RANGE],
            sample_rates: SAMPLE_RATES.to_vec(),
            realtime: self.realtime,
            tunable: true,
        }
    }

    fn sample_rate(&self) -> f64 {
        self.sample_rate
    }

    fn set_sample_rate(&mut self, hz: f64) -> Result<f64, DeviceError> {
        if self.is_streaming() {
            return Err(DeviceError::Streaming);
        }
        if !SAMPLE_RATES.contains(&hz) {
            return Err(DeviceError::Unsupported(format!("sample rate {hz} Hz")));
        }
        self.sample_rate = hz;
        Ok(hz)
    }

    fn center(&self) -> f64 {
        f64::from_bits(self.live.center_bits.load(Ordering::Relaxed))
    }

    fn set_center(&mut self, hz: f64) -> Result<f64, DeviceError> {
        if !hz.is_finite() {
            return Err(DeviceError::Unsupported(format!(
                "centre frequency {hz} Hz"
            )));
        }
        // Like hardware, tune to the nearest frequency the device can do.
        let tuned = hz.clamp(FREQ_RANGE.0, FREQ_RANGE.1);
        self.live
            .center_bits
            .store(tuned.to_bits(), Ordering::Relaxed);
        Ok(tuned)
    }

    fn params(&self) -> Vec<(ParamDesc, ParamValue)> {
        let desc = ParamDesc {
            id: NOISE_PARAM.into(),
            label: "Noise floor".into(),
            group: None,
            kind: ParamKind::Float {
                min: NOISE_RANGE.0,
                max: NOISE_RANGE.1,
                step: 1.0,
                log: false,
            },
            default: ParamValue::Float(self.scene.noise_dbfs.unwrap_or(NOISE_RANGE.0)),
            unit: Some("dBFS".into()),
            flags: ParamFlags {
                live: true,
                ..ParamFlags::default()
            },
            role: None,
        };
        vec![(desc, ParamValue::Float(self.noise_dbfs()))]
    }

    fn set_param(&mut self, id: &str, value: &ParamValue) -> Result<ParamValue, DeviceError> {
        if id != NOISE_PARAM {
            return Err(DeviceError::UnknownParam(id.to_string()));
        }
        let dbfs = value.as_float().filter(|v| v.is_finite()).ok_or_else(|| {
            DeviceError::InvalidValue {
                id: id.to_string(),
                reason: "expected a number".into(),
            }
        })?;
        let dbfs = dbfs.clamp(NOISE_RANGE.0, NOISE_RANGE.1);
        self.live
            .noise_bits
            .store(dbfs.to_bits(), Ordering::Relaxed);
        Ok(ParamValue::Float(dbfs))
    }

    fn start(&mut self, mut sink: Box<dyn IqSink>) -> Result<(), DeviceError> {
        if self.is_streaming() {
            return Err(DeviceError::Streaming);
        }
        // Reap a thread that ended by itself at the sample limit.
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        self.live.stop.store(false, Ordering::Relaxed);

        let live = Arc::clone(&self.live);
        let scene = self.scene.clone();
        let (rate, realtime, limit, seed) =
            (self.sample_rate, self.realtime, self.limit, self.seed);

        let thread = thread::Builder::new()
            .name("hugin-sim".into())
            .spawn(move || {
                let block_len = BLOCK_LEN.min(sink.block_len());
                let mut noise = f64::from_bits(live.noise_bits.load(Ordering::Relaxed));
                let mut generator = Generator::new(
                    &Scene {
                        noise_dbfs: Some(noise),
                        ..scene.clone()
                    },
                    rate,
                    seed,
                );
                let started = Instant::now();
                let mut produced: u64 = 0;

                while !live.stop.load(Ordering::Relaxed) {
                    let n = match limit {
                        Some(limit) if produced >= limit => {
                            sink.event(SourceEvent::EndOfStream);
                            break;
                        }
                        Some(limit) => block_len.min((limit - produced) as usize),
                        None => block_len,
                    };

                    // A changed noise level takes effect at a block boundary.
                    let wanted = f64::from_bits(live.noise_bits.load(Ordering::Relaxed));
                    if wanted != noise {
                        noise = wanted;
                        let position = generator.position();
                        generator = Generator::new(
                            &Scene {
                                noise_dbfs: Some(noise),
                                ..scene.clone()
                            },
                            rate,
                            seed,
                        );
                        generator.skip(position);
                    }

                    match sink.acquire() {
                        Some(mut block) => {
                            let center = f64::from_bits(live.center_bits.load(Ordering::Relaxed));
                            generator.fill(center, &mut block[..n]);
                            sink.submit(block, n);
                        }
                        None => {
                            generator.skip(n as u64);
                            sink.lost(n as u64);
                        }
                    }
                    produced += n as u64;

                    if realtime {
                        let due = started + Duration::from_secs_f64(produced as f64 / rate);
                        if let Some(wait) = due.checked_duration_since(Instant::now()) {
                            thread::sleep(wait);
                        }
                    }
                }
            })
            .map_err(|err| {
                DeviceError::Backend(format!("could not start the simulator thread: {err}"))
            })?;
        self.thread = Some(thread);
        Ok(())
    }

    fn stop(&mut self) -> Result<(), DeviceError> {
        let thread = self.thread.take().ok_or(DeviceError::NotStreaming)?;
        self.live.stop.store(true, Ordering::Relaxed);
        let _ = thread.join();
        Ok(())
    }

    fn is_streaming(&self) -> bool {
        self.thread
            .as_ref()
            .is_some_and(|thread| !thread.is_finished())
    }
}

impl Drop for SimReceiver {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hugin_buf::SharedBufferPool;
    use hugin_device::IqBlockMut;
    use num_complex::Complex32;
    use std::sync::Mutex;
    use std::sync::mpsc;

    #[test]
    fn rates_of_wideband_receivers_are_taken() {
        let mut receiver = SimReceiver::new(Scene::default());
        for rate in [2_500_000.0, 6_000_000.0, 10_000_000.0] {
            assert_eq!(receiver.set_sample_rate(rate), Ok(rate));
            assert!(receiver.capabilities().sample_rates.contains(&rate));
        }
        assert!(receiver.set_sample_rate(1_234_567.0).is_err());
    }

    /// Collects everything a receiver delivers.
    #[derive(Default)]
    struct Collected {
        samples: Vec<Complex32>,
        blocks: usize,
        lost: u64,
    }

    struct TestSink {
        pool: Arc<SharedBufferPool<Complex32>>,
        collected: Arc<Mutex<Collected>>,
        events: mpsc::Sender<SourceEvent>,
        /// Refuse every n-th block, as an overloaded engine would.
        refuse_every: Option<usize>,
        acquired: usize,
    }

    impl IqSink for TestSink {
        fn acquire(&mut self) -> Option<IqBlockMut> {
            self.acquired += 1;
            if self
                .refuse_every
                .is_some_and(|n| self.acquired.is_multiple_of(n))
            {
                return None;
            }
            Some(self.pool.get())
        }

        fn submit(&mut self, block: IqBlockMut, len: usize) {
            let mut collected = self.collected.lock().unwrap();
            collected.samples.extend_from_slice(&block[..len]);
            collected.blocks += 1;
        }

        fn lost(&mut self, samples: u64) {
            self.collected.lock().unwrap().lost += samples;
        }

        fn event(&mut self, event: SourceEvent) {
            let _ = self.events.send(event);
        }

        fn block_len(&self) -> usize {
            self.pool.buffer_len()
        }
    }

    fn run_to_end(mut receiver: SimReceiver, refuse_every: Option<usize>) -> Collected {
        let collected = Arc::new(Mutex::new(Collected::default()));
        let (events, event_rx) = mpsc::channel();
        let sink = TestSink {
            pool: SharedBufferPool::new(2, 4096),
            collected: Arc::clone(&collected),
            events,
            refuse_every,
            acquired: 0,
        };
        receiver.start(Box::new(sink)).unwrap();
        let event = event_rx
            .recv_timeout(Duration::from_secs(10))
            .expect("no end of stream");
        assert_eq!(event, SourceEvent::EndOfStream);
        // The thread ends right after the event.
        while receiver.is_streaming() {
            thread::sleep(Duration::from_millis(1));
        }
        drop(receiver);
        Arc::try_unwrap(collected)
            .ok()
            .expect("sink still alive")
            .into_inner()
            .unwrap()
    }

    #[test]
    fn bounded_run_delivers_exactly_the_limit() {
        let receiver = SimReceiver::new(Scene::forty_metres())
            .with_realtime(false)
            .with_limit(10_000);
        let collected = run_to_end(receiver, None);
        assert_eq!(collected.samples.len(), 10_000);
        assert_eq!(collected.blocks, 3);
        assert_eq!(collected.lost, 0);

        // The same samples as the generator alone produces.
        let mut expected = vec![Complex32::default(); 10_000];
        let mut generator = Generator::new(&Scene::forty_metres(), DEFAULT_RATE, 1);
        for block in expected.chunks_mut(4096) {
            generator.fill(Scene::DEFAULT_CENTER_HZ, block);
        }
        assert_eq!(collected.samples, expected);
    }

    #[test]
    fn refused_blocks_are_reported_lost() {
        let receiver = SimReceiver::new(Scene::forty_metres())
            .with_realtime(false)
            .with_limit(4096 * 10);
        let collected = run_to_end(receiver, Some(5));
        assert_eq!(collected.lost, 4096 * 2);
        assert_eq!(collected.samples.len(), 4096 * 8);
    }

    #[test]
    fn realtime_run_is_paced() {
        // 38400 samples at 768 kS/s take 50 ms.
        let receiver = SimReceiver::new(Scene::forty_metres()).with_limit(38_400);
        let started = Instant::now();
        let collected = run_to_end(receiver, None);
        let elapsed = started.elapsed();
        assert_eq!(collected.samples.len(), 38_400);
        assert!(
            elapsed >= Duration::from_millis(40),
            "finished in {elapsed:?}"
        );
        assert!(elapsed < Duration::from_secs(2), "took {elapsed:?}");
    }

    #[test]
    fn stop_ends_an_unbounded_run() {
        let mut receiver = SimReceiver::new(Scene::forty_metres());
        let collected = Arc::new(Mutex::new(Collected::default()));
        let (events, _event_rx) = mpsc::channel();
        let sink = TestSink {
            pool: SharedBufferPool::new(2, 4096),
            collected: Arc::clone(&collected),
            events,
            refuse_every: None,
            acquired: 0,
        };
        assert_eq!(receiver.stop(), Err(DeviceError::NotStreaming));
        receiver.start(Box::new(sink)).unwrap();
        assert!(receiver.is_streaming());
        assert_eq!(
            receiver.set_sample_rate(192_000.0),
            Err(DeviceError::Streaming)
        );
        thread::sleep(Duration::from_millis(30));
        receiver.stop().unwrap();
        assert!(!receiver.is_streaming());
        // The sink was dropped with the thread.
        assert_eq!(Arc::strong_count(&collected), 1);
        assert!(collected.lock().unwrap().blocks > 0);
    }

    #[test]
    fn settings_and_arguments() {
        let args = DeviceArgs::new("sim")
            .with("rate", "192000")
            .with("center", "14200000")
            .with("realtime", "false")
            .with("samples", "1000");
        let mut receiver = SimReceiver::from_args(Scene::forty_metres(), &args).unwrap();
        assert_eq!(receiver.sample_rate(), 192_000.0);
        assert_eq!(receiver.center(), 14_200_000.0);
        assert!(!receiver.capabilities().realtime);

        assert_eq!(receiver.set_center(-5.0), Ok(0.0));
        assert!(receiver.set_sample_rate(123.0).is_err());

        assert_eq!(
            receiver.set_param("noise", &ParamValue::Float(-90.0)),
            Ok(ParamValue::Float(-90.0))
        );
        assert_eq!(
            receiver.set_param("noise", &ParamValue::Int(0)),
            Ok(ParamValue::Float(-20.0))
        );
        assert_eq!(receiver.params()[0].1, ParamValue::Float(-20.0));
        assert!(matches!(
            receiver.set_param("gain", &ParamValue::Int(1)),
            Err(DeviceError::UnknownParam(_))
        ));
        assert!(matches!(
            receiver.set_param("noise", &ParamValue::Str("loud".into())),
            Err(DeviceError::InvalidValue { .. })
        ));

        let bad = DeviceArgs::new("sim").with("rate", "fast");
        assert!(matches!(
            SimReceiver::from_args(Scene::forty_metres(), &bad),
            Err(DeviceError::InvalidArg { .. })
        ));
        let unknown = DeviceArgs::new("sim").with("colour", "blue");
        assert!(SimReceiver::from_args(Scene::forty_metres(), &unknown).is_err());
    }
}
