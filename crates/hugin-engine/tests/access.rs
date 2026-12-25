//! Who an engine lets in, and what each may do there.

#[path = "support/test_engine.rs"]
mod test_engine;

use hugin_client::{Client, ClientError, ServerEvent};
use hugin_dev_sim::SimDriver;
use hugin_proto::{
    Access, AudioCodec, ChannelConfig, ClientMsg, Command, MediaKind, ServerMsg, StateChange,
    StreamSpec,
};
use hugin_types::DeviceArgs;
use std::time::Duration;
use test_engine::{TestEngine, Transport};

async fn next(client: &mut Client) -> ServerEvent {
    tokio::time::timeout(Duration::from_secs(10), client.recv())
        .await
        .expect("timed out waiting for the engine")
        .expect("protocol error")
        .expect("engine closed the connection")
}

/// The engine's answer to a command.
async fn answer(client: &mut Client, req: u32, cmd: Command) -> Result<(), String> {
    client.send(&ClientMsg::Cmd { req, cmd }).await.unwrap();
    loop {
        if let ServerEvent::Msg(ServerMsg::CmdResult { req: got, result }) = next(client).await
            && got == req
        {
            return result;
        }
    }
}

async fn refused(engine: &TestEngine) -> String {
    match Client::connect_with(&engine.endpoint, "test", &engine.net).await {
        Err(ClientError::Rejected(reason)) => reason,
        Err(other) => panic!("refused in another way: {other}"),
        Ok(_) => panic!("let in"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_key_the_engine_does_not_know_is_refused_by_name() {
    let engine = TestEngine::start_listed(vec![Box::new(SimDriver)]);
    let key = engine.client_key();
    let reason = refused(&engine).await;
    assert!(reason.contains(&key.fingerprint().to_string()), "{reason}");
    assert!(reason.contains(&key.to_text()), "{reason}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_listed_key_is_let_in() {
    let engine = TestEngine::start_listed(vec![Box::new(SimDriver)]);
    engine.authorize(&["me"]);
    let (mut client, welcome) = engine.connect("test").await;
    assert_eq!(welcome.access, Access::Control);
    let opened = answer(&mut client, 1, Command::OpenDevice(DeviceArgs::new("sim"))).await;
    assert_eq!(opened, Ok(()));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_key_that_may_only_listen_cannot_command() {
    let engine = TestEngine::start_listed(vec![Box::new(SimDriver)]);
    // Something to listen to, set up by the machine's own.
    let handle = engine.engine.handle();
    for cmd in [
        Command::OpenDevice(DeviceArgs::new("sim")),
        Command::StartStream,
        Command::CreateChannel(ChannelConfig {
            freq_hz: 7_100_000.0,
            demod: "hugin.demod.usb".into(),
        }),
    ] {
        handle.command(cmd).await.unwrap().unwrap();
    }

    engine.authorize(&["guest listen"]);
    let (mut client, welcome) = engine.connect("guest").await;
    assert_eq!(welcome.access, Access::Listen);
    let channel = welcome.snapshot.channels[0].id;

    // Every command is answered, and none is carried out.
    for req in 0..100 {
        let result = answer(&mut client, req, Command::SetCenter(14_100_000.0)).await;
        let reason = result.expect_err("a listener's command was carried out");
        assert!(reason.contains("listen"), "{reason}");
    }
    let closed = answer(&mut client, 100, Command::RemoveChannel(channel)).await;
    assert!(closed.is_err());

    // What it may: ask how the engine is doing, and listen.
    client.send(&ClientMsg::Stats { req: 7 }).await.unwrap();
    client
        .send(&ClientMsg::Subscribe {
            sub: 1,
            spec: StreamSpec::Audio {
                channel,
                codec: AudioCodec::Pcm16,
            },
        })
        .await
        .unwrap();
    let (mut stats, mut audio) = (false, 0);
    while !stats || audio < 5 {
        match next(&mut client).await {
            ServerEvent::Msg(ServerMsg::Stats { req: 7, .. }) => stats = true,
            ServerEvent::Msg(ServerMsg::State { change, .. }) => {
                assert!(
                    !matches!(
                        change,
                        StateChange::Device(_) | StateChange::ChannelRemoved(_)
                    ),
                    "the state changed under a listener: {change:?}"
                );
            }
            ServerEvent::Media(header, _) if header.kind == MediaKind::Audio => audio += 1,
            _ => {}
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_list_is_followed_as_it_changes() {
    let engine = TestEngine::start_listed(vec![Box::new(SimDriver)]);
    refused(&engine).await;
    // Added while the engine runs: let in, without a restart.
    engine.authorize(&["me"]);
    let (client, welcome) = engine.connect("test").await;
    assert_eq!(welcome.access, Access::Control);
    drop(client);
    // Taken away: refused the next time.
    std::fs::write(&engine.authorized_keys, "# nobody\n").unwrap();
    refused(&engine).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_socket_on_this_machine_has_full_control() {
    let engine = TestEngine::start(Transport::Unix, vec![Box::new(SimDriver)]);
    let (mut client, welcome) = engine.connect("local").await;
    assert_eq!(welcome.access, Access::Control);
    let opened = answer(&mut client, 1, Command::OpenDevice(DeviceArgs::new("sim"))).await;
    assert_eq!(opened, Ok(()));
}
