//! A receiver that stops delivering without a word, as one that is
//! unplugged does, is noticed by the engine.

use hugin_device::{Capabilities, DeviceError, DeviceInfo, Driver, IqSink, Receiver};
use hugin_engine::Engine;
use hugin_proto::{Command, EngineState};
use hugin_types::{DeviceArgs, ParamDesc, ParamValue};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

/// Starts, and then never delivers a sample.
struct SilentReceiver {
    sink: Option<Box<dyn IqSink>>,
}

impl Receiver for SilentReceiver {
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            freq_ranges: vec![(0.0, 30e6)],
            sample_rates: vec![768_000.0],
            realtime: true,
            tunable: true,
        }
    }

    fn sample_rate(&self) -> f64 {
        768_000.0
    }

    fn set_sample_rate(&mut self, hz: f64) -> Result<f64, DeviceError> {
        Ok(hz)
    }

    fn center(&self) -> f64 {
        7_100_000.0
    }

    fn set_center(&mut self, hz: f64) -> Result<f64, DeviceError> {
        Ok(hz)
    }

    fn params(&self) -> Vec<(ParamDesc, ParamValue)> {
        Vec::new()
    }

    fn set_param(&mut self, id: &str, _value: &ParamValue) -> Result<ParamValue, DeviceError> {
        Err(DeviceError::UnknownParam(id.to_string()))
    }

    fn start(&mut self, sink: Box<dyn IqSink>) -> Result<(), DeviceError> {
        self.sink = Some(sink);
        Ok(())
    }

    fn stop(&mut self) -> Result<(), DeviceError> {
        self.sink = None;
        Ok(())
    }

    fn is_streaming(&self) -> bool {
        self.sink.is_some()
    }
}

struct SilentDriver;

impl Driver for SilentDriver {
    fn name(&self) -> &'static str {
        "silent"
    }

    fn enumerate(&self) -> Result<Vec<DeviceInfo>, DeviceError> {
        Ok(Vec::new())
    }

    fn open(&self, _args: &DeviceArgs) -> Result<Box<dyn Receiver>, DeviceError> {
        Ok(Box::new(SilentReceiver { sink: None }))
    }
}

async fn snapshot(engine: &Engine) -> EngineState {
    let handle = engine.handle();
    let (direct, _messages) = mpsc::unbounded_channel();
    let joined = handle.join("watcher".into(), direct).await.unwrap();
    handle.leave(joined.client_id);
    joined.snapshot
}

#[tokio::test(flavor = "multi_thread")]
async fn a_receiver_that_goes_silent_is_stopped() {
    let engine = Engine::start(vec![Box::new(SilentDriver)], hugin_plugins::registry());
    let handle = engine.handle();
    let open = Command::OpenDevice(DeviceArgs::new("silent"));
    handle.command(open).await.unwrap().unwrap();
    handle.command(Command::StartStream).await.unwrap().unwrap();
    assert!(snapshot(&engine).await.device.unwrap().streaming);

    let started = Instant::now();
    loop {
        // The receiver stays open; only its stream is given up.
        let device = snapshot(&engine).await.device.unwrap();
        if !device.streaming {
            break;
        }
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "a silent receiver was left streaming"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    // Not before it had a fair chance to deliver something.
    assert!(started.elapsed() > Duration::from_secs(1));
}
