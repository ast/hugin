//! What the path between engine and client must hold up to: a client that
//! stops taking what it is sent, and an engine that is not the one it was.

#[path = "support/test_engine.rs"]
mod test_engine;

use hugin_client::{Client, ClientError, ServerEvent};
use hugin_dev_sim::SimDriver;
use hugin_net::{Identity, PublicKey};
use hugin_proto::{ClientMsg, Command, Endpoint, ServerMsg, SpectrumSource, StreamSpec, Traces};
use hugin_types::DeviceArgs;
use std::time::{Duration, Instant};
use test_engine::{TestEngine, Transport, both};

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

#[tokio::test(flavor = "multi_thread")]
async fn a_client_that_stops_reading_holds_nobody_up() {
    both(async |transport| {
        let engine = TestEngine::start(transport, vec![Box::new(SimDriver)]);
        let (mut stalled, _) = engine.connect("stalled").await;
        ok(&mut stalled, Command::OpenDevice(DeviceArgs::new("sim"))).await;
        ok(&mut stalled, Command::StartStream).await;
        // Wide rows, as fast as they come: more than any socket buffers
        // for long.
        let spec = StreamSpec::Spectrum {
            source: SpectrumSource::Wideband,
            f_lo: 7_000_000.0,
            f_hi: 7_190_000.0,
            bins: 4096,
            max_fps: 60,
            traces: Traces {
                max: true,
                avg: true,
                min: true,
            },
        };
        for sub in 0..16 {
            let spec = spec.clone();
            stalled
                .send(&ClientMsg::Subscribe { sub, spec })
                .await
                .unwrap();
            loop {
                if let ServerMsg::SubResult { result, .. } = next_msg(&mut stalled).await {
                    result.expect("subscription refused");
                    break;
                }
            }
        }
        // From here on it takes nothing.

        let (mut other, _) = engine.connect("other").await;
        let mut slowest = Duration::ZERO;
        let mut missed = 0;
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(4) {
            let asked = Instant::now();
            other.send(&ClientMsg::Ping(1)).await.unwrap();
            assert_eq!(next_msg(&mut other).await, ServerMsg::Pong(1));
            slowest = slowest.max(asked.elapsed());

            other.send(&ClientMsg::Stats { req: 2 }).await.unwrap();
            let ServerMsg::Stats { stats, .. } = next_msg(&mut other).await else {
                panic!("expected the statistics");
            };
            // Either its rows are being skipped and counted, or it has
            // been let go for being too far behind. Both are in order;
            // waiting for it is not.
            match stats.clients.iter().find(|client| client.name == "stalled") {
                Some(client) => missed = client.spectrum_rows_missed,
                None => missed = u64::MAX,
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(
            slowest < Duration::from_millis(250),
            "{transport:?}: a ping took {slowest:?}"
        );
        assert!(
            missed > 0,
            "{transport:?}: the stalled client missed nothing"
        );
        drop(stalled);
    })
    .await;
}

#[tokio::test]
async fn an_engine_is_remembered_when_first_met() {
    let engine = TestEngine::start(Transport::Quic, Vec::new());
    let (first, _) = engine.connect("first").await;
    assert!(first.met_now());
    let key = first.engine_key().expect("an engine over QUIC has a key");

    let (again, _) = engine.connect("again").await;
    assert!(!again.met_now());
    assert_eq!(again.engine_key(), Some(key));

    let Endpoint::Quic(addr) = &engine.endpoint else {
        unreachable!()
    };
    let known = std::fs::read_to_string(&engine.net.known_engines).unwrap();
    assert_eq!(known, format!("{addr} {}\n", key.to_text()));
}

#[tokio::test]
async fn an_engine_with_another_key_than_last_time_is_refused() {
    let engine = TestEngine::start(Transport::Quic, Vec::new());
    let Endpoint::Quic(addr) = &engine.endpoint else {
        unreachable!()
    };
    // As if another engine had been met at this address before.
    let before: PublicKey = Identity::generate().public_key();
    std::fs::create_dir_all(engine.net.known_engines.parent().unwrap()).unwrap();
    std::fs::write(
        &engine.net.known_engines,
        format!("{addr} {}\n", before.to_text()),
    )
    .unwrap();

    let err = Client::connect_with(&engine.endpoint, "wary", &engine.net)
        .await
        .err()
        .expect("connected to an engine with a changed key");
    let ClientError::EngineKeyChanged { pinned, found, .. } = &err else {
        panic!("{err}");
    };
    assert_eq!(*pinned, before.fingerprint());
    assert_ne!(found, pinned);
    // What is said tells both keys and where the remembered one is kept.
    let text = err.to_string();
    assert!(
        text.contains(&pinned.to_string()) && text.contains(&found.to_string()),
        "{text}"
    );
    assert!(text.contains("known_engines"), "{text}");
    // Nothing was changed by the attempt.
    let known = std::fs::read_to_string(&engine.net.known_engines).unwrap();
    assert_eq!(known, format!("{addr} {}\n", before.to_text()));
}

#[tokio::test]
async fn a_local_engine_has_no_key_and_needs_none() {
    let engine = TestEngine::start(Transport::Unix, Vec::new());
    let (client, _) = engine.connect("local").await;
    assert_eq!(client.engine_key(), None);
    assert!(client.link_stats().is_none());
    assert!(!engine.net.identity.exists());
}

/// A QUIC engine on a port of the test's choosing, that can be stopped.
struct Stoppable {
    serving: tokio::task::JoinHandle<()>,
    _engine: hugin_engine::Engine,
}

impl Stoppable {
    async fn start(addr: std::net::SocketAddr, identity: &Identity) -> Stoppable {
        let engine = hugin_engine::Engine::start(Vec::new(), hugin_plugins::registry());
        // An engine stopped within this process lets go of its port a
        // moment after it is told to.
        let mut tries = 0;
        let listener = loop {
            match hugin_net::QuicListener::bind(addr, identity) {
                Ok(listener) => break listener,
                Err(err) if tries == 40 => panic!("{err}"),
                Err(_) => {
                    tries += 1;
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            }
        };
        let serving = tokio::spawn(hugin_engine::serve_quic(
            listener,
            engine.handle(),
            std::sync::Arc::new(hugin_net::Admission::Anyone),
        ));
        Stoppable {
            serving,
            _engine: engine,
        }
    }

    async fn stop(self) {
        self.serving.abort();
        let _ = self.serving.await;
    }
}

fn free_port() -> std::net::SocketAddr {
    let socket = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    socket.local_addr().unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_keeps_trying_and_comes_back_when_the_engine_does() {
    let dir = tempfile::tempdir().unwrap();
    let net = hugin_client::NetConfig {
        identity: dir.path().join("identity.key"),
        known_engines: dir.path().join("known_engines"),
        accept_new: true,
    };
    let addr = free_port();
    let engine_key = dir.path().join("engine.key");
    let mut reconnect =
        hugin_client::Reconnect::new(Endpoint::Quic(addr.to_string()), "patient", net);

    // Nobody is there until the first attempt has given up: it says so,
    // waits and tries again.
    let later = {
        let identity = Identity::load_or_create(&engine_key).unwrap();
        tokio::spawn(async move {
            tokio::time::sleep(hugin_net::HANDSHAKE_TIMEOUT + Duration::from_millis(200)).await;
            Stoppable::start(addr, &identity).await
        })
    };
    let mut waits = 0;
    let (mut client, _) = reconnect.connect(|_, _| waits += 1).await.unwrap();
    assert!(waits >= 1, "connected to nobody");
    let engine = later.await.unwrap();

    // The engine goes away: the client is told, without being asked.
    engine.stop().await;
    let lost = tokio::time::timeout(Duration::from_secs(10), async {
        while let Ok(Some(_)) = client.recv().await {}
    })
    .await;
    assert!(
        lost.is_ok(),
        "the client never noticed that the engine was gone"
    );

    // The same engine, back at its address: the client is let in again.
    let identity = Identity::load_or_create(&engine_key).unwrap();
    let engine = Stoppable::start(addr, &identity).await;
    let (mut client, _) = reconnect.connect(|_, _| {}).await.unwrap();
    assert!(!client.met_now());
    client.send(&ClientMsg::Ping(5)).await.unwrap();
    assert_eq!(next_msg(&mut client).await, ServerMsg::Pong(5));
    engine.stop().await;

    // Another engine in its place: trying again cannot help, and it stops.
    let _impostor = Stoppable::start(addr, &Identity::generate()).await;
    let err = reconnect.connect(|_, _| {}).await.err().expect("let in");
    assert!(matches!(err, ClientError::EngineKeyChanged { .. }), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn no_question_is_left_without_an_answer_or_an_end() {
    // A client that asks a thousand things before it reads one answer is
    // either answered every one, in order, or let go for being too far
    // behind. It is never left waiting for answers that will not come.
    both(async |transport| {
        let engine = TestEngine::start(transport, vec![Box::new(SimDriver)]);
        let (mut client, _) = engine.connect("hasty").await;
        const ASKED: u32 = 1000;
        let mut let_go = false;
        for req in 0..ASKED {
            let sent = tokio::time::timeout(
                Duration::from_secs(5),
                client.send(&ClientMsg::Stats { req }),
            )
            .await
            .unwrap_or_else(|_| panic!("could not ask question {req}"));
            if sent.is_err() {
                let_go = true;
                break;
            }
        }
        let mut answered = 0;
        while answered < ASKED && !let_go {
            match tokio::time::timeout(Duration::from_secs(5), client.recv()).await {
                Ok(Ok(Some(ServerEvent::Msg(ServerMsg::Stats { req, .. })))) => {
                    assert_eq!(req, answered, "answers come in the order asked");
                    answered += 1;
                }
                Ok(Ok(Some(_))) => {}
                Ok(Ok(None) | Err(_)) => let_go = true,
                Err(_) => panic!("{answered} of {ASKED} answered, and then nothing"),
            }
        }
    })
    .await;
}

#[tokio::test]
async fn an_engine_asked_for_by_name_must_keep_its_key_wherever_it_is() {
    // The engine first met under the name.
    let first = TestEngine::start(Transport::Quic, Vec::new());
    let (met, _) = Client::connect_named(&first.endpoint, "Shack", "by name", &first.net)
        .await
        .unwrap();
    assert!(met.met_now());
    let known = std::fs::read_to_string(&first.net.known_engines).unwrap();
    assert!(known.starts_with("name:shack ed25519 "), "{known}");

    // Another engine that takes the name, at an address never seen.
    let other = TestEngine::start(Transport::Quic, Vec::new());
    let err = Client::connect_named(&other.endpoint, "shack", "by name", &first.net)
        .await
        .err()
        .expect("connected to another engine under the name");
    let ClientError::EngineKeyChanged { engine, .. } = &err else {
        panic!("{err}");
    };
    assert_eq!(engine, "shack");

    // The first one again, were it to move, is still itself.
    let (again, _) = Client::connect_named(&first.endpoint, "SHACK", "by name", &first.net)
        .await
        .unwrap();
    assert!(!again.met_now());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_engine_not_met_before_is_not_trusted_unasked() {
    let engine = TestEngine::start(Transport::Quic, vec![Box::new(SimDriver)]);
    let careful = hugin_client::NetConfig {
        accept_new: false,
        ..engine.net.clone()
    };
    let unknown = match Client::connect_with(&engine.endpoint, "careful", &careful).await {
        Err(ClientError::UnknownEngine(unknown)) => unknown,
        Err(other) => panic!("refused in another way: {other}"),
        Ok(_) => panic!("trusted unasked"),
    };
    let said = ClientError::UnknownEngine(unknown.clone()).to_string();
    assert!(
        said.contains(&unknown.key.fingerprint().to_string()),
        "{said}"
    );
    assert!(
        !careful.known_engines.exists(),
        "remembered without being told to"
    );
    // Asked again, it answers the same: nothing was decided.
    assert!(matches!(
        Client::connect_with(&engine.endpoint, "careful", &careful).await,
        Err(ClientError::UnknownEngine(_))
    ));

    // Trusted by the user, it is the engine with that key and no other.
    unknown.trust().unwrap();
    let (client, _) = Client::connect_with(&engine.endpoint, "careful", &careful)
        .await
        .unwrap();
    assert_eq!(client.engine_key(), Some(unknown.key));
    assert!(!client.met_now());
}
