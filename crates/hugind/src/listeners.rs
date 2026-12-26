use crate::door::Door;
use anyhow::{Context, Result};
use hugin_engine::{Engine, bind_unix, serve_quic, serve_unix};
use hugin_net::{Admission, Identity, QuicCloser, QuicListener};
use hugin_proto::Endpoint;
use std::path::PathBuf;
use std::sync::Arc;
use tracing::info;

/// Where the engine listens, and what is needed to stop doing so.
#[derive(Default)]
pub(crate) struct Listeners {
    socket_files: Vec<PathBuf>,
    closers: Vec<QuicCloser>,
    pub(crate) quic_ports: Vec<u16>,
    /// Who this engine is to clients on other machines. Made when first
    /// needed, and then kept: clients remember it.
    pub(crate) identity: Option<Identity>,
    pub(crate) reachable_from_outside: bool,
    /// Whom the network listeners let in. Read when first needed.
    admission: Option<Arc<Admission>>,
}

impl Listeners {
    /// Listens on every endpoint and serves the engine's clients there.
    pub(crate) async fn open(
        endpoints: &[Endpoint],
        door: &Door,
        engine: &Engine,
    ) -> Result<Listeners> {
        let mut listeners = Listeners::default();
        for endpoint in endpoints {
            match endpoint {
                Endpoint::Unix(path) => {
                    let listener = bind_unix(path)
                        .with_context(|| format!("could not listen on {endpoint}"))?;
                    listeners.socket_files.push(path.clone());
                    tokio::spawn(serve_unix(listener, engine.handle()));
                }
                Endpoint::Quic(addr) => {
                    let bind = tokio::net::lookup_host(addr.as_str())
                        .await
                        .with_context(|| format!("could not listen on {endpoint}"))?
                        .next()
                        .with_context(|| format!("{endpoint} is no address of this machine"))?;
                    let listener = QuicListener::bind(bind, listeners.identity()?)?;
                    let local = listener.local_addr();
                    listeners.quic_ports.push(local.port());
                    listeners.closers.push(listener.closer());
                    listeners.reachable_from_outside |= !local.ip().is_loopback();
                    let admission = listeners.admission(door)?;
                    tokio::spawn(serve_quic(listener, engine.handle(), admission));
                }
            }
            info!(%endpoint, "listening");
        }
        Ok(listeners)
    }

    fn identity(&mut self) -> Result<&Identity> {
        if self.identity.is_none() {
            let path = identity_path()?;
            let loaded = Identity::load_or_create(&path)?;
            info!(
                key = %loaded.public_key().fingerprint(),
                file = %path.display(),
                "this engine's key"
            );
            self.identity = Some(loaded);
        }
        Ok(self.identity.as_ref().expect("just made"))
    }

    fn admission(&mut self, door: &Door) -> Result<Arc<Admission>> {
        if self.admission.is_none() {
            self.admission = Some(door.admission()?);
        }
        Ok(Arc::clone(self.admission.as_ref().expect("just made")))
    }

    /// Stops listening. Clients on other machines are told, so that they
    /// know at once and can begin to look for the engine again.
    pub(crate) async fn close(self) {
        for closer in &self.closers {
            closer.close("the engine is shutting down").await;
        }
        for path in self.socket_files {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Where the engine's key is kept: the service's state directory when
/// systemd gives one, else the user's own.
fn identity_path() -> Result<PathBuf> {
    std::env::var_os("STATE_DIRECTORY")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join("identity.key"))
        .or_else(Identity::default_path)
        .context("no home directory and no STATE_DIRECTORY to keep the engine's key in")
}
