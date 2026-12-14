//! Fetches what Hugin knows from elsewhere, and keeps it in the cache
//! directory: the EiBi schedules of shortwave broadcasts, the space
//! weather from NOAA, and, only when the user asks for it, the catalogue
//! of known kinds of signal from sigidwiki.com.
//!
//! Nothing here runs by itself: a program decides when to fetch. The
//! engine never does. A fetch says only what an HTTP request must; no
//! word of the user or their receiver goes out.

mod eibi_cache;
mod sigid_cache;
mod swpc_cache;
#[cfg(test)]
mod test_server;

pub use eibi_cache::{EibiCache, Fetched};
pub use sigid_cache::SigidCache;
pub use swpc_cache::SwpcCache;

use std::time::Duration;

/// What asks: the program by name, and nothing else.
fn agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .user_agent(concat!("hugin/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}
