use crate::link::Link;
use crate::registry::Registry;
use std::sync::Arc;
use tokio::sync::watch;

/// What every tool works with.
pub struct Context {
    pub registry: Arc<Registry>,
    /// Set when the server is closing.
    closing: watch::Sender<bool>,
}

impl Context {
    pub fn new(registry: Arc<Registry>) -> Context {
        Context {
            registry,
            closing: watch::Sender::new(false),
        }
    }

    /// A connection to the engine a tool call means, with the engine's name.
    pub async fn link(&self, engine: Option<&str>) -> Result<(String, Link), String> {
        self.registry.link(engine).await
    }

    /// Tells the tools at work that the server is closing: those that
    /// changed an engine for the time of a measurement end it and put
    /// things back.
    pub fn close(&self) {
        self.closing.send_replace(true);
    }

    /// Returns once the server is closing.
    pub async fn closed(&self) {
        let mut closing = self.closing.subscribe();
        // The sender is `self`, so waiting cannot fail.
        let _ = closing.wait_for(|closing| *closing).await;
    }
}
