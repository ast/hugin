//! The signals subscription over a real socket, with the simulator as the
//! receiver: what the engine finds in the simulator's scene.

use hugin_client::{Client, ServerEvent};
use hugin_dev_sim::SimDriver;
use hugin_engine::{Engine, bind_unix, serve_unix};
use hugin_proto::{ClientMsg, Command, Endpoint, ServerMsg, Signal, StreamSpec, SubInfo};
use std::time::Duration;
use tempfile::TempDir;

struct TestEngine {
    endpoint: Endpoint,
    _engine: Engine,
    _dir: TempDir,
}

fn start_engine() -> TestEngine {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("hugind.sock");
    let engine = Engine::start(vec![Box::new(SimDriver)], hugin_plugins::registry());
    let listener = bind_unix(&path).unwrap();
    tokio::spawn(serve_unix(listener, engine.handle()));
    TestEngine {
        endpoint: Endpoint::Unix(path),
        _engine: engine,
        _dir: dir,
    }
}

async fn next_msg(client: &mut Client) -> ServerMsg {
    loop {
        let event = tokio::time::timeout(Duration::from_secs(20), client.recv())
            .await
            .expect("timed out waiting for the engine")
            .expect("protocol error")
            .expect("engine closed the connection");
        if let ServerEvent::Msg(msg) = event {
            return msg;
        }
    }
}

async fn command(client: &mut Client, cmd: Command) {
    client.send(&ClientMsg::Cmd { req: 99, cmd }).await.unwrap();
    loop {
        if let ServerMsg::CmdResult { req: 99, result } = next_msg(client).await {
            return result.unwrap();
        }
    }
}

async fn subscribe(client: &mut Client, sub: u32, spec: StreamSpec) -> Result<SubInfo, String> {
    client
        .send(&ClientMsg::Subscribe { sub, spec })
        .await
        .unwrap();
    loop {
        if let ServerMsg::SubResult { sub: got, result } = next_msg(client).await {
            assert_eq!(got, sub);
            return result;
        }
    }
}

async fn next_report(client: &mut Client, sub: u32) -> Vec<Signal> {
    loop {
        if let ServerMsg::Signals {
            sub: got, signals, ..
        } = next_msg(client).await
            && got == sub
        {
            return signals;
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_signals_of_the_scene_are_found() {
    let engine = start_engine();
    let (mut client, _) = Client::connect(&engine.endpoint, "test").await.unwrap();
    // As fast as the machine goes: a second of signal takes less.
    command(
        &mut client,
        Command::OpenDevice("sim,realtime=false".parse().unwrap()),
    )
    .await;
    command(&mut client, Command::StartStream).await;

    let spec = StreamSpec::Signals {
        threshold_db: 10.0,
        every_ms: 1000,
    };
    assert_eq!(
        subscribe(&mut client, 5, spec).await,
        Ok(SubInfo::Signals { every_ms: 1000 })
    );
    // The first report may hold rows from before the FFT had filled.
    next_report(&mut client, 5).await;
    let signals = next_report(&mut client, 5).await;

    // The scene's six stations, by where each is strongest: the carriers
    // of CW, of the plain carrier and of the AM stations, and one of the
    // two tones of each sideband station.
    let near = |freq_hz: f64, within_hz: f64| {
        signals
            .iter()
            .find(|signal| (signal.peak_hz - freq_hz).abs() <= within_hz)
            .unwrap_or_else(|| panic!("nothing at {freq_hz} Hz in {signals:#?}"))
    };
    near(7_030_000.0, 300.0);
    let carrier = near(7_050_000.0, 150.0);
    assert!(carrier.width_hz() < 1000.0, "{carrier:?}");
    assert!((carrier.peak_dbfs + 60.0).abs() < 3.0, "{carrier:?}");
    assert!(carrier.snr_db > 30.0, "{carrier:?}");
    near(7_120_000.0, 2500.0);
    near(7_180_000.0, 2500.0);
    // An AM station with a steady 1 kHz tone is three lines a kilohertz
    // apart, too far to be taken for one; with a 400 Hz tone it is one
    // signal, carrier and both sidebands.
    near(7_199_000.0, 150.0);
    near(7_200_000.0, 150.0);
    near(7_201_000.0, 150.0);
    let broadcast = near(7_300_000.0, 150.0);
    assert!(
        broadcast.lo_hz < 7_299_700.0 && broadcast.hi_hz > 7_300_300.0,
        "{broadcast:?}"
    );
    near(7_300_000.0, 150.0);
    // And nothing where the scene has nothing.
    assert!(
        signals
            .iter()
            .all(|signal| (7_025_000.0..7_305_000.0).contains(&signal.peak_hz)),
        "{signals:#?}"
    );
    assert!(signals.len() <= 12, "{signals:#?}");
    assert!(signals.windows(2).all(|pair| pair[0].lo_hz < pair[1].lo_hz));
}

#[tokio::test(flavor = "multi_thread")]
async fn nonsense_is_refused() {
    let engine = start_engine();
    let (mut client, _) = Client::connect(&engine.endpoint, "test").await.unwrap();
    for (threshold_db, every_ms) in [(1.0, 1000), (f32::NAN, 1000), (10.0, 10), (10.0, 3_600_000)] {
        let spec = StreamSpec::Signals {
            threshold_db,
            every_ms,
        };
        assert!(subscribe(&mut client, 5, spec).await.is_err());
    }
}
