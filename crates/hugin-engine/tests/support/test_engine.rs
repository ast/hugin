//! An engine for a test to connect to, over either transport.

// Shared by test programs that each use a part of it.
#![allow(dead_code)]

use hugin_client::{Client, NetConfig};
use hugin_device::Driver;
use hugin_engine::{Engine, bind_unix, serve_quic, serve_unix};
use hugin_net::{Identity, QuicListener};
use hugin_proto::Endpoint;
use tempfile::TempDir;

/// How a test's clients reach its engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transport {
    /// One stream for everything, as on the machine the engine runs on.
    Unix,
    /// Lanes of their own, as between machines.
    Quic,
}

pub struct TestEngine {
    pub endpoint: Endpoint,
    pub engine: Engine,
    pub net: NetConfig,
    _dir: TempDir,
}

impl TestEngine {
    pub fn start(transport: Transport, drivers: Vec<Box<dyn Driver>>) -> TestEngine {
        let dir = tempfile::tempdir().unwrap();
        let engine = Engine::start(drivers, hugin_plugins::registry());
        let endpoint = match transport {
            Transport::Unix => {
                let path = dir.path().join("hugind.sock");
                tokio::spawn(serve_unix(bind_unix(&path).unwrap(), engine.handle()));
                Endpoint::Unix(path)
            }
            Transport::Quic => {
                let identity = Identity::generate();
                let listener =
                    QuicListener::bind("127.0.0.1:0".parse().unwrap(), &identity).unwrap();
                let addr = listener.local_addr();
                tokio::spawn(serve_quic(listener, engine.handle()));
                Endpoint::Quic(addr.to_string())
            }
        };
        // Clients of a test have a key and a memory of their own, not
        // those of whoever runs the tests.
        let net = NetConfig {
            identity: dir.path().join("client").join("identity.key"),
            known_engines: dir.path().join("client").join("known_engines"),
        };
        TestEngine {
            endpoint,
            engine,
            net,
            _dir: dir,
        }
    }

    pub async fn connect(&self, name: &str) -> (Client, hugin_proto::Welcome) {
        Client::connect_with(&self.endpoint, name, &self.net)
            .await
            .unwrap()
    }
}

/// Runs a test over each transport in turn.
pub async fn both(test: impl AsyncFn(Transport)) {
    for transport in [Transport::Unix, Transport::Quic] {
        eprintln!("over {transport:?}");
        test(transport).await;
    }
}
