//! An engine for a test to connect to, over either transport.

// Shared by test programs that each use a part of it.
#![allow(dead_code)]

use hugin_client::{Client, NetConfig};
use hugin_device::Driver;
use hugin_engine::{Engine, bind_unix, serve_quic, serve_unix};
use hugin_net::{Admission, AuthorizedKeys, Identity, PublicKey, QuicListener};
use hugin_proto::Endpoint;
use std::path::PathBuf;
use std::sync::Arc;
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
    /// The keys the engine lets in, when it was started with a list.
    pub authorized_keys: PathBuf,
    _dir: TempDir,
}

impl TestEngine {
    /// An engine that lets anyone in.
    pub fn start(transport: Transport, drivers: Vec<Box<dyn Driver>>) -> TestEngine {
        Self::start_with(transport, drivers, false)
    }

    /// An engine on the network that lets in the keys in its file of
    /// authorised keys, which is not there to begin with.
    pub fn start_listed(drivers: Vec<Box<dyn Driver>>) -> TestEngine {
        Self::start_with(Transport::Quic, drivers, true)
    }

    fn start_with(transport: Transport, drivers: Vec<Box<dyn Driver>>, listed: bool) -> TestEngine {
        let dir = tempfile::tempdir().unwrap();
        let engine = Engine::start(drivers, hugin_plugins::registry());
        let authorized_keys = dir.path().join("authorized_keys");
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
                let admission = if listed {
                    Admission::Listed(AuthorizedKeys::load(&authorized_keys).unwrap())
                } else {
                    Admission::Anyone
                };
                tokio::spawn(serve_quic(listener, engine.handle(), Arc::new(admission)));
                Endpoint::Quic(addr.to_string())
            }
        };
        // Clients of a test have a key and a memory of their own, not
        // those of whoever runs the tests.
        let net = NetConfig {
            identity: dir.path().join("client").join("identity.key"),
            known_engines: dir.path().join("client").join("known_engines"),
            accept_new: true,
        };
        TestEngine {
            endpoint,
            engine,
            net,
            authorized_keys,
            _dir: dir,
        }
    }

    /// The key the test's clients show, made if there is none yet.
    pub fn client_key(&self) -> PublicKey {
        Identity::load_or_create(&self.net.identity)
            .unwrap()
            .public_key()
    }

    /// Writes the engine's list of authorised keys anew: `lines` are
    /// what stands after each key, the test client's.
    pub fn authorize(&self, lines: &[&str]) {
        let key = self.client_key().to_text();
        let text: String = lines.iter().map(|rest| format!("{key} {rest}\n")).collect();
        // Under another name first, so that the engine never reads half.
        let draft = self.authorized_keys.with_extension("draft");
        std::fs::write(&draft, text).unwrap();
        std::fs::rename(&draft, &self.authorized_keys).unwrap();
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
