use crate::{Backoff, Client, ClientError, EngineRef, NetConfig};
use hugin_proto::{Endpoint, Welcome};
use std::time::Duration;

/// Connects to an engine and keeps at it: for the first connection and
/// for each one after the engine was lost.
pub struct Reconnect {
    engine: EngineRef,
    name: String,
    config: NetConfig,
    backoff: Backoff,
}

impl Reconnect {
    /// How long an engine asked for by name is looked for at each attempt.
    const LOOKUP: Duration = Duration::from_secs(3);

    /// `name` is what this client calls itself to the engine.
    pub fn new(engine: impl Into<EngineRef>, name: &str, config: NetConfig) -> Reconnect {
        Reconnect {
            engine: engine.into(),
            name: name.to_string(),
            config,
            backoff: Backoff::new(),
        }
    }

    /// The engine that is connected to.
    pub fn engine(&self) -> &EngineRef {
        &self.engine
    }

    /// Changes which engine the next attempt is made at.
    pub fn set_engine(&mut self, engine: EngineRef) {
        self.engine = engine;
        self.backoff.reset();
    }

    /// Tries until the engine answers. Before each wait `waiting` is told
    /// why the last attempt failed and how long the wait is.
    ///
    /// An engine asked for by name is looked up at every attempt, so one
    /// that has got a new address is found where it now is.
    ///
    /// An error is returned only when trying again cannot help: see
    /// `ClientError::is_final`.
    pub async fn connect(
        &mut self,
        mut waiting: impl FnMut(&ClientError, Duration),
    ) -> Result<(Client, Welcome), ClientError> {
        loop {
            match self.attempt().await {
                Ok(connected) => {
                    self.backoff.reset();
                    return Ok(connected);
                }
                Err(err) if err.is_final() => return Err(err),
                Err(err) => {
                    let delay = self.backoff.next_delay();
                    waiting(&err, delay);
                    tokio::time::sleep(delay).await;
                }
            }
        }
    }

    async fn attempt(&self) -> Result<(Client, Welcome), ClientError> {
        match &self.engine {
            EngineRef::At(endpoint) => {
                Client::connect_with(endpoint, &self.name, &self.config).await
            }
            EngineRef::Named(engine) => {
                let endpoint = lookup(engine.clone(), Self::LOOKUP).await?;
                Client::connect_named(&endpoint, engine, &self.name, &self.config).await
            }
        }
    }

    /// The wait after a connection that was lost at once, so that an
    /// engine that takes clients only to drop them is not hammered.
    pub fn next_delay(&mut self) -> Duration {
        self.backoff.next_delay()
    }
}

/// Where the engine called `name` is now. The search blocks, so it has a
/// thread of its own.
#[cfg(feature = "discovery")]
pub(crate) async fn lookup(name: String, within: Duration) -> Result<Endpoint, ClientError> {
    tokio::task::spawn_blocking(move || crate::resolve(&name, within))
        .await
        .map_err(|err| crate::DiscoveryError::Mdns(err.to_string()))?
        .map_err(ClientError::from)
}

#[cfg(not(feature = "discovery"))]
pub(crate) async fn lookup(_name: String, _within: Duration) -> Result<Endpoint, ClientError> {
    Err(crate::DiscoveryError::Unavailable.into())
}
