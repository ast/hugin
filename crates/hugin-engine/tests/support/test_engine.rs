//! An engine for a test to connect to, over either transport.

// Shared by test programs that each use a part of it.
#![allow(dead_code)]

#[path = "test_client.rs"]
mod test_client;

use hugin_client::{Client, NetConfig};
use hugin_dev_sim::SimDriver;
use hugin_device::Driver;
use hugin_engine::{Engine, EngineConfig, bind_unix, serve_quic, serve_unix};
use hugin_net::{Admission, AuthorizedKeys, Identity, PublicKey, QuicListener};
use hugin_proto::{Command, Endpoint};
use hugin_types::DeviceArgs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tempfile::TempDir;
pub use test_client::TestClient;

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

    /// An engine that lets anyone in and has the simulated receiver to
    /// open.
    pub fn with_sim(transport: Transport) -> TestEngine {
        Self::start(transport, vec![Box::new(SimDriver)])
    }

    /// An engine on the network that lets in the keys in its file of
    /// authorised keys, which is not there to begin with.
    pub fn start_listed(drivers: Vec<Box<dyn Driver>>) -> TestEngine {
        Self::start_with(Transport::Quic, drivers, true)
    }

    /// An engine with the simulated receiver that puts it in standby
    /// when nobody has used it for this long, or (`None`) never.
    pub fn resting_after(transport: Transport, standby_after: Option<Duration>) -> TestEngine {
        let config = EngineConfig { standby_after };
        Self::start_as(transport, vec![Box::new(SimDriver)], false, config)
    }

    fn start_with(transport: Transport, drivers: Vec<Box<dyn Driver>>, listed: bool) -> TestEngine {
        Self::start_as(transport, drivers, listed, EngineConfig::default())
    }

    fn start_as(
        transport: Transport,
        drivers: Vec<Box<dyn Driver>>,
        listed: bool,
        config: EngineConfig,
    ) -> TestEngine {
        let dir = tempfile::tempdir().unwrap();
        let engine = Engine::start_with(drivers, hugin_plugins::registry(), config);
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
        TestEngine {
            endpoint,
            engine,
            net: net_config(&dir.path().join("client")),
            authorized_keys,
            _dir: dir,
        }
    }

    /// The key the test's clients show, made if there is none yet.
    pub fn client_key(&self) -> PublicKey {
        Identity::load_or_create(self.net.identity.as_deref().unwrap())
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

    /// Opens the simulated receiver and starts it, as the machine's own.
    pub async fn start_sim(&self) {
        self.command(Command::OpenDevice(DeviceArgs::new("sim")))
            .await;
        self.command(Command::StartStream).await;
    }

    /// A command of the machine's own, which must be carried out.
    pub async fn command(&self, cmd: Command) {
        let handle = self.engine.handle();
        handle.command(cmd).await.unwrap().unwrap();
    }

    pub async fn connect(&self, name: &str) -> (TestClient, hugin_proto::Welcome) {
        let (client, welcome) = Client::connect_with(&self.endpoint, name, &self.net)
            .await
            .unwrap();
        (TestClient(client), welcome)
    }
}

/// A key and a memory of engines of a test's own in `dir`, not those of
/// whoever runs the tests. Engines are taken on trust.
pub fn net_config(dir: &Path) -> NetConfig {
    NetConfig {
        identity: Some(dir.join("identity.key")),
        known_engines: Some(dir.join("known_engines")),
        accept_new: true,
    }
}

/// Runs a test over each transport in turn.
pub async fn both(test: impl AsyncFn(Transport)) {
    for transport in [Transport::Unix, Transport::Quic] {
        eprintln!("over {transport:?}");
        test(transport).await;
    }
}
