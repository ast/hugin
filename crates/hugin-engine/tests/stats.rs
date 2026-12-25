//! The engine's statistics, asked for by a client.

#[path = "support/test_engine.rs"]
mod test_engine;

use hugin_client::{Client, ServerEvent};
use hugin_dev_sim::SimDriver;
use hugin_proto::{
    ChannelConfig, ClientMsg, Command, EngineStats, ServerMsg, SpectrumConfig, SpectrumSource,
    StreamSpec, Traces,
};
use hugin_types::DeviceArgs;
use std::time::Duration;
use test_engine::{TestEngine, Transport, both};

fn start_engine(transport: Transport) -> TestEngine {
    TestEngine::start(transport, vec![Box::new(SimDriver)])
}

async fn next_msg(client: &mut Client) -> ServerMsg {
    loop {
        let event = tokio::time::timeout(Duration::from_secs(10), client.recv())
            .await
            .expect("timed out waiting for the engine")
            .expect("protocol error")
            .expect("engine closed the connection");
        if let ServerEvent::Msg(msg) = event {
            return msg;
        }
    }
}

async fn ok(client: &mut Client, cmd: Command) {
    client.send(&ClientMsg::Cmd { req: 9, cmd }).await.unwrap();
    loop {
        if let ServerMsg::CmdResult { req: 9, result } = next_msg(client).await {
            result.expect("command refused");
            return;
        }
    }
}

async fn stats(client: &mut Client) -> EngineStats {
    client.send(&ClientMsg::Stats { req: 3 }).await.unwrap();
    loop {
        if let ServerMsg::Stats { req: 3, stats } = next_msg(client).await {
            return *stats;
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_running_stream_is_counted() {
    both(async |transport| {
        let engine = start_engine(transport);
        let (mut client, _) = engine.connect("meter").await;

        // Nothing runs yet, but the client itself is there.
        let idle = stats(&mut client).await;
        assert_eq!(idle.stream, None);
        assert_eq!(idle.clients.len(), 1);
        assert_eq!(idle.clients[0].name, "meter");

        ok(&mut client, Command::OpenDevice(DeviceArgs::new("sim"))).await;
        ok(&mut client, Command::StartStream).await;
        let config = ChannelConfig {
            freq_hz: 7_200_000.0,
            demod: "hugin.demod.am".into(),
        };
        ok(&mut client, Command::CreateChannel(config)).await;

        tokio::time::sleep(Duration::from_millis(300)).await;
        let first = stats(&mut client).await;
        tokio::time::sleep(Duration::from_millis(1000)).await;
        let second = stats(&mut client).await;
        assert!(second.uptime_us > first.uptime_us);
        let elapsed = (second.uptime_us - first.uptime_us) as f64 * 1e-6;

        let (before, after) = (first.stream.unwrap(), second.stream.unwrap());
        assert_eq!(after.sample_rate, 768_000.0);
        // The simulator keeps time: samples arrive at the sample rate.
        let rate = (after.delivered_samples - before.delivered_samples) as f64 / elapsed;
        assert!(
            (rate / 768_000.0 - 1.0).abs() < 0.1,
            "{rate} samples per second"
        );
        assert_eq!(after.lost_samples, 0);

        let names: Vec<&str> = after.workers.iter().map(|w| w.name.as_str()).collect();
        assert_eq!(names, ["spectrum", "channel 1"]);
        for (worker, earlier) in after.workers.iter().zip(&before.workers) {
            assert_eq!(worker.dropped_samples, 0, "{}", worker.name);
            // Each did some work in that second, and less than a second of it.
            let busy = worker.busy_ns - earlier.busy_ns;
            let cpu = worker.cpu_ns - earlier.cpu_ns;
            let wall = (elapsed * 1e9) as u64;
            assert!(busy > 0 && busy < wall, "{} busy {busy} ns", worker.name);
            assert!(cpu > 0 && cpu < wall, "{} cpu {cpu} ns", worker.name);
        }

        // The counters belong to the stream and go with it.
        ok(&mut client, Command::StopStream).await;
        assert_eq!(stats(&mut client).await.stream, None);
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_that_does_not_keep_up_is_counted() {
    both(async |transport| {
        let engine = start_engine(transport);
        let (mut watcher, _) = engine.connect("watcher").await;
        ok(&mut watcher, Command::OpenDevice(DeviceArgs::new("sim"))).await;
        // Many rows, so that a socket fills quickly.
        let spectrum = SpectrumConfig {
            rows_per_s: 200.0,
            ..SpectrumConfig::default()
        };
        ok(&mut watcher, Command::SetSpectrum(spectrum)).await;
        ok(&mut watcher, Command::StartStream).await;

        // A client that asks for all of it and then reads nothing.
        let (mut stalled, _) = engine.connect("stalled").await;
        let spec = StreamSpec::Spectrum {
            source: SpectrumSource::Wideband,
            f_lo: 6_800_000.0,
            f_hi: 7_400_000.0,
            bins: 4096,
            max_fps: 200,
            traces: Traces {
                max: true,
                avg: true,
                min: true,
            },
        };
        stalled
            .send(&ClientMsg::Subscribe { sub: 1, spec })
            .await
            .unwrap();

        // While it reads nothing its socket fills, the connection waits for
        // room, and rows pass it by.
        tokio::time::sleep(Duration::from_millis(2000)).await;

        // Once it reads again it is told what it missed.
        let gap = loop {
            if let ServerMsg::Gap { sub, missed } = next_msg(&mut stalled).await {
                break (sub, missed);
            }
        };
        assert_eq!(gap.0, 1);
        assert!(gap.1 > 0);

        // And it has been counted; the client that reads has missed nothing.
        let stats = stats(&mut watcher).await;
        let missed = |name: &str| {
            stats
                .clients
                .iter()
                .find(|client| client.name == name)
                .map(|client| client.spectrum_rows_missed)
        };
        assert!(missed("stalled") >= Some(gap.1 as u64));
        assert_eq!(missed("watcher"), Some(0));
    })
    .await;
}
