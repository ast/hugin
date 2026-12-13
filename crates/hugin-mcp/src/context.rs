use crate::link::Link;
use crate::registry::Registry;
use std::sync::Arc;

/// What every tool works with.
pub struct Context {
    pub registry: Arc<Registry>,
}

impl Context {
    /// A connection to the engine a tool call means, with the engine's name.
    pub async fn link(&self, engine: Option<&str>) -> Result<(String, Link), String> {
        self.registry.link(engine).await
    }
}
