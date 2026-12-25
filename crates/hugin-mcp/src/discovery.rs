//! Keeps the registry up to date with the engines that announce
//! themselves on the local network.

use crate::registry::Registry;
use hugin_client::{Discovery, DiscoveryEvent};
use std::sync::Arc;

/// Starts the search. It goes on until what is returned is dropped.
pub fn start(registry: Arc<Registry>) -> Result<Discovery, String> {
    Discovery::start(move |event| match event {
        DiscoveryEvent::Found(engine) => registry.discovered(&engine.name, engine.endpoint),
        DiscoveryEvent::Lost(name) => registry.lost(&name),
    })
    .map_err(|err| err.to_string())
}
