use crate::link::CLOSED_BY_US;
use std::time::Duration;

/// How long a closing engine waits for its clients to have heard of it.
const FAREWELL: Duration = Duration::from_secs(1);

/// Ends a listener and every connection made through it, from outside
/// the task that accepts.
#[derive(Debug, Clone)]
pub struct QuicCloser {
    pub(crate) endpoint: quinn::Endpoint,
}

impl QuicCloser {
    /// Tells every client that the engine is closing, and why, and waits
    /// a moment for the word to have gone out. An engine that just exits
    /// leaves its clients to find out by hearing nothing.
    pub async fn close(&self, reason: &str) {
        self.endpoint.close(CLOSED_BY_US, reason.as_bytes());
        let _ = tokio::time::timeout(FAREWELL, self.endpoint.wait_idle()).await;
    }
}
