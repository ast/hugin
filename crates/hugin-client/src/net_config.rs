use hugin_net::{Identity, KnownEngines};
use std::path::PathBuf;

/// Where a client keeps what it needs to meet engines on other machines:
/// its own key, and the keys of the engines it has met.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetConfig {
    /// Made the first time it is needed.
    pub identity: PathBuf,
    pub known_engines: PathBuf,
}

impl NetConfig {
    /// The user's own: `~/.local/state/hugin/identity.key` and
    /// `~/.config/hugin/known_engines`.
    pub fn for_user() -> NetConfig {
        NetConfig {
            identity: Identity::default_path(),
            known_engines: KnownEngines::default_path(),
        }
    }
}
