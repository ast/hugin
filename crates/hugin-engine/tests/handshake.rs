//! Handshake, shared control and late-joiner behaviour over a real Unix socket.

#[path = "support/test_engine.rs"]
mod test_engine;

use hugin_client::{Client, ServerEvent};
use hugin_engine::bind_unix;
use hugin_proto::{ClientMsg, Command, EngineState, ServerMsg, SpectrumConfig, StateChange};
use std::time::Duration;
use test_engine::{TestEngine, Transport, both};

fn start_engine(transport: Transport) -> TestEngine {
    TestEngine::start(transport, Vec::new())
}

async fn next_msg(client: &mut Client) -> ServerMsg {
    let event = tokio::time::timeout(Duration::from_secs(5), client.recv())
        .await
        .expect("timed out waiting for the engine")
        .expect("protocol error")
        .expect("engine closed the connection");
    match event {
        ServerEvent::Msg(msg) => msg,
        ServerEvent::Media(..) => panic!("unexpected media frame"),
    }
}

#[tokio::test]
async fn handshake_gives_id_and_snapshot() {
    both(async |transport| {
        let engine = start_engine(transport);
        let (_a, welcome_a) = engine.connect("a").await;
        let (_b, welcome_b) = engine.connect("b").await;

        assert_ne!(welcome_a.client_id, welcome_b.client_id);
        assert_eq!(welcome_a.revision, 0);
        assert_eq!(welcome_a.snapshot, EngineState::default());
        assert_eq!(welcome_b.snapshot, EngineState::default());
    })
    .await;
}

#[tokio::test]
async fn ping_is_echoed() {
    both(async |transport| {
        let engine = start_engine(transport);
        let (mut client, _) = engine.connect("pinger").await;
        client.send(&ClientMsg::Ping(0xDEAD_BEEF)).await.unwrap();
        assert_eq!(next_msg(&mut client).await, ServerMsg::Pong(0xDEAD_BEEF));
    })
    .await;
}

#[tokio::test]
async fn state_change_reaches_every_client_and_late_joiners() {
    both(async |transport| {
        let engine = start_engine(transport);
        let (mut a, welcome_a) = engine.connect("a").await;
        let (mut b, _) = engine.connect("b").await;

        let config = SpectrumConfig {
            fft_size: 4096,
            ..SpectrumConfig::default()
        };
        a.send(&ClientMsg::Cmd {
            req: 7,
            cmd: Command::SetSpectrum(config),
        })
        .await
        .unwrap();

        let expected = ServerMsg::State {
            rev: 1,
            origin: Some(welcome_a.client_id),
            change: StateChange::Spectrum(config),
        };

        // The other client sees the change, attributed to the client that made it.
        assert_eq!(next_msg(&mut b).await, expected);

        // The originator gets both the result and the change, in either order.
        let mut from_a = vec![next_msg(&mut a).await, next_msg(&mut a).await];
        let result = ServerMsg::CmdResult {
            req: 7,
            result: Ok(()),
        };
        assert!(from_a.contains(&result), "no command result in {from_a:?}");
        from_a.retain(|msg| *msg != result);
        assert_eq!(from_a, vec![expected]);

        // A client that connects afterwards starts from the changed state.
        let (_c, welcome_c) = engine.connect("c").await;
        assert_eq!(welcome_c.revision, 1);
        assert_eq!(welcome_c.snapshot.spectrum, config);
    })
    .await;
}

#[tokio::test]
async fn invalid_command_is_refused_without_changing_state() {
    both(async |transport| {
        let engine = start_engine(transport);
        let (mut a, _) = engine.connect("a").await;

        let bad = SpectrumConfig {
            fft_size: 1000,
            ..SpectrumConfig::default()
        };
        a.send(&ClientMsg::Cmd {
            req: 1,
            cmd: Command::SetSpectrum(bad),
        })
        .await
        .unwrap();
        match next_msg(&mut a).await {
            ServerMsg::CmdResult {
                req: 1,
                result: Err(reason),
            } => {
                assert!(
                    reason.contains("power of two"),
                    "unexpected reason: {reason}"
                )
            }
            other => panic!("expected a refusal, got {other:?}"),
        }

        let (_b, welcome_b) = engine.connect("b").await;
        assert_eq!(welcome_b.revision, 0);
        assert_eq!(welcome_b.snapshot, EngineState::default());
    })
    .await;
}

#[tokio::test]
async fn stale_socket_is_replaced_but_live_one_is_not() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sub").join("hugind.sock");

    // A socket file nobody listens on, as left behind by a killed engine.
    drop(bind_unix(&path).unwrap());
    assert!(path.exists());

    let live = bind_unix(&path).expect("a stale socket should be replaced");
    let err = bind_unix(&path).expect_err("a live socket must not be replaced");
    assert_eq!(err.kind(), std::io::ErrorKind::AddrInUse);
    drop(live);
}
