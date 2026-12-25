//! A receiver opened behind a frequency converter (`lo=`): every frequency
//! the engine tells its clients is the antenna's.

use hugin_client::{Client, ServerEvent};
use hugin_dev_sim::SimDriver;
use hugin_engine::{Engine, bind_unix, serve_unix};
use hugin_proto::{ClientMsg, Command, DeviceState, Endpoint, ServerMsg, StateChange};
use hugin_types::ParamValue;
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

/// Sends a command and waits for its result. Returns it with the device
/// state it led to, if it changed the device.
async fn run(client: &mut Client, cmd: Command) -> (Result<(), String>, Option<DeviceState>) {
    client.send(&ClientMsg::Cmd { req: 1, cmd }).await.unwrap();
    let mut result = None;
    let mut device = None;
    loop {
        let event = tokio::time::timeout(Duration::from_secs(5), client.recv())
            .await
            .expect("timed out waiting for the engine")
            .expect("protocol error")
            .expect("engine closed the connection");
        match event {
            ServerEvent::Msg(ServerMsg::CmdResult { result: r, .. }) => {
                result = Some(r);
                // The result may overtake the state change; the answer
                // to a ping sent after it does not.
                client.send(&ClientMsg::Ping(0)).await.unwrap();
            }
            ServerEvent::Msg(ServerMsg::State {
                change: StateChange::Device(state),
                ..
            }) => device = state,
            ServerEvent::Msg(ServerMsg::Pong(_)) => {
                return (result.expect("a pong before the result"), device);
            }
            _ => {}
        }
    }
}

fn lo_of(device: &DeviceState) -> Option<ParamValue> {
    device
        .params
        .iter()
        .find(|(desc, _)| desc.id == "converter_lo")
        .map(|(_, value)| value.clone())
}

#[tokio::test]
async fn clients_see_the_antennas_frequencies() {
    let engine = start_engine();
    let (mut client, _) = Client::connect(&engine.endpoint, "test").await.unwrap();

    let args = "sim,lo=125000000,center=7100000".parse().unwrap();
    let (result, device) = run(&mut client, Command::OpenDevice(args)).await;
    result.unwrap();
    let device = device.unwrap();
    assert_eq!(device.center_hz, 7.1e6);
    assert_eq!(lo_of(&device), Some(ParamValue::Float(125e6)));

    run(&mut client, Command::StartStream).await.0.unwrap();
    let (result, device) = run(&mut client, Command::SetCenter(14.2e6)).await;
    result.unwrap();
    assert_eq!(device.unwrap().center_hz, 14.2e6);

    let (result, device) = run(
        &mut client,
        Command::SetDeviceParam {
            id: "converter_lo".into(),
            value: ParamValue::Float(124_998_700.0),
        },
    )
    .await;
    result.unwrap();
    let device = device.unwrap();
    assert_eq!(device.center_hz, 14.2e6);
    assert_eq!(lo_of(&device), Some(ParamValue::Float(124_998_700.0)));
}

#[tokio::test]
async fn a_bad_lo_is_refused_and_the_open_device_kept() {
    let engine = start_engine();
    let (mut client, _) = Client::connect(&engine.endpoint, "test").await.unwrap();
    let (result, device) = run(&mut client, Command::OpenDevice("sim".parse().unwrap())).await;
    result.unwrap();
    assert!(device.is_some());

    let (result, _) = run(
        &mut client,
        Command::OpenDevice("sim,lo=abc".parse().unwrap()),
    )
    .await;
    assert!(result.unwrap_err().contains("'lo'"));
    // Nothing was closed for an argument that could be refused at once.
    let (result, device) = run(&mut client, Command::SetCenter(7.2e6)).await;
    result.unwrap();
    assert_eq!(device.unwrap().center_hz, 7.2e6);
}

#[tokio::test]
async fn no_frequency_below_zero_is_told() {
    let engine = start_engine();
    let (mut client, _) = Client::connect(&engine.endpoint, "test").await.unwrap();

    // Without a centre the antenna is on shortwave, not where the
    // driver's own default lands behind the converter.
    let args = "sim,lo=125000000".parse().unwrap();
    let (result, device) = run(&mut client, Command::OpenDevice(args)).await;
    result.unwrap();
    assert_eq!(device.unwrap().center_hz, 7.1e6);

    let (result, device) = run(&mut client, Command::SetCenter(-5e6)).await;
    result.unwrap();
    assert_eq!(device.unwrap().center_hz, 0.0);

    // The simulator tunes to 2 GHz: nothing is left above this.
    let args = "sim,lo=2000000000".parse().unwrap();
    let (result, _) = run(&mut client, Command::OpenDevice(args)).await;
    assert!(result.unwrap_err().contains("'lo'"));
}
