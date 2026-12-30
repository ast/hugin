//! What stops without a word is noticed by the engine: a receiver that no
//! longer delivers, as one that is unplugged, and a thread of its own that
//! failed.

use hugin_dev_sim::SimDriver;
use hugin_device::{Capabilities, DeviceError, DeviceInfo, Driver, IqSink, Receiver};
use hugin_engine::Engine;
use hugin_plugin_api::{DemodInfo, Demodulator, PluginError, Registry};
use hugin_proto::{ChannelConfig, ChannelStatus, Command, EngineState};
use hugin_types::{ChannelId, DeviceArgs, ParamDesc, ParamValue};
use num_complex::Complex32;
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
    let (direct, _messages) = mpsc::channel(8);
    let joined = handle
        .join("watcher".into(), hugin_proto::Access::Control, direct)
        .await
        .unwrap();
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
    assert!(
        snapshot(&engine)
            .await
            .device
            .unwrap()
            .stream
            .is_streaming()
    );

    let started = Instant::now();
    loop {
        // The receiver stays open; only its stream is given up.
        let device = snapshot(&engine).await.device.unwrap();
        if !device.stream.is_streaming() {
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

/// A demodulator that fails at the first samples it is given.
struct Faulty;

impl Demodulator for Faulty {
    fn audio_rate(&self) -> u32 {
        12_000
    }

    fn params(&self) -> Vec<(ParamDesc, ParamValue)> {
        Vec::new()
    }

    fn set_param(&mut self, id: &str, _value: &ParamValue) -> Result<ParamValue, PluginError> {
        Err(PluginError::UnknownParam(id.to_string()))
    }

    fn passband(&self) -> (f32, f32) {
        (-1000.0, 1000.0)
    }

    fn process(&mut self, _iq: &[Complex32], _audio: &mut Vec<f32>) {
        panic!("a faulty demodulator, for the test");
    }

    fn reset(&mut self) {}

    fn clone_box(&self) -> Box<dyn Demodulator> {
        Box::new(Faulty)
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_channel_whose_thread_failed_is_shown_as_not_running() {
    let mut plugins = Registry::new();
    let info = DemodInfo {
        id: "test.faulty",
        name: "Faulty",
        channel_rate: 12_000,
    };
    plugins.register_demod(info, || Box::new(Faulty));
    let engine = Engine::start(vec![Box::new(SimDriver)], plugins);
    let handle = engine.handle();
    let open = Command::OpenDevice(DeviceArgs::new("sim"));
    handle.command(open).await.unwrap().unwrap();
    handle.command(Command::StartStream).await.unwrap().unwrap();
    let config = ChannelConfig {
        freq_hz: 7_100_000.0,
        demod: "test.faulty".into(),
    };
    let create = Command::CreateChannel(config);
    handle.command(create).await.unwrap().unwrap();
    // A channel works only while somebody listens to it.
    let _listener = handle.audio(ChannelId(1)).await.unwrap().unwrap();

    let started = Instant::now();
    loop {
        let state = snapshot(&engine).await;
        if state.channels[0].status == ChannelStatus::Idle {
            // The rest of the engine carries on.
            assert!(state.device.unwrap().stream.is_streaming());
            break;
        }
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "a channel without its thread was left as active"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}
