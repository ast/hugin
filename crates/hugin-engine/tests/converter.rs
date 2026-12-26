//! A receiver opened behind a frequency converter (`lo=`): every frequency
//! the engine tells its clients is the antenna's.

#[path = "support/test_engine.rs"]
mod test_engine;

use hugin_proto::{Command, DeviceState};
use hugin_types::ParamValue;
use test_engine::{TestClient, TestEngine, both};

/// A command's result, with the device as it then was if the command
/// changed it.
async fn run(client: &mut TestClient, cmd: Command) -> (Result<(), String>, Option<DeviceState>) {
    let (result, changes) = client.command(cmd).await;
    (result, changes.device())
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
    both(async |transport| {
        let engine = TestEngine::with_sim(transport);
        let (mut client, _) = engine.connect("test").await;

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
    })
    .await;
}

#[tokio::test]
async fn a_bad_lo_is_refused_and_the_open_device_kept() {
    both(async |transport| {
        let engine = TestEngine::with_sim(transport);
        let (mut client, _) = engine.connect("test").await;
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
    })
    .await;
}

#[tokio::test]
async fn no_frequency_below_zero_is_told() {
    both(async |transport| {
        let engine = TestEngine::with_sim(transport);
        let (mut client, _) = engine.connect("test").await;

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
    })
    .await;
}
