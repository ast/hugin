use crate::{Backoff, Client, ClientError, NetConfig};
use hugin_proto::{Endpoint, Welcome};
use std::time::Duration;

/// Connects to an engine and keeps at it: for the first connection and
/// for each one after the engine was lost.
pub struct Reconnect {
    endpoint: Endpoint,
    name: String,
    config: NetConfig,
    backoff: Backoff,
}

impl Reconnect {
    pub fn new(endpoint: Endpoint, name: &str, config: NetConfig) -> Reconnect {
        Reconnect {
            endpoint,
            name: name.to_string(),
            config,
            backoff: Backoff::new(),
        }
    }

    pub fn endpoint(&self) -> &Endpoint {
        &self.endpoint
    }

    /// Tries until the engine answers. Before each wait `waiting` is told
    /// why the last attempt failed and how long the wait is.
    ///
    /// An error is returned only when trying again cannot help: see
    /// `ClientError::is_final`.
    pub async fn connect(
        &mut self,
        mut waiting: impl FnMut(&ClientError, Duration),
    ) -> Result<(Client, Welcome), ClientError> {
        loop {
            match Client::connect_with(&self.endpoint, &self.name, &self.config).await {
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

    /// The wait after a connection that was lost at once, so that an
    /// engine that takes clients only to drop them is not hammered.
    pub fn next_delay(&mut self) -> Duration {
        self.backoff.next_delay()
    }
}
