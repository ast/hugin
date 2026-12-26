use hugin_net::{Identity, KnownEngines};
use std::path::PathBuf;

/// Where a client keeps what it needs to meet engines on other machines:
/// its own key, and the keys of the engines it has met.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetConfig {
    /// Made the first time it is needed.
    pub identity: Option<PathBuf>,
    pub known_engines: Option<PathBuf>,
    /// Whether an engine met for the first time is taken on trust and
    /// remembered. If not, meeting one ends with
    /// `ClientError::UnknownEngine`, for the user to decide.
    pub accept_new: bool,
}

impl NetConfig {
    /// The user's own: `~/.local/state/hugin/identity.key` and
    /// `~/.config/hugin/known_engines`. Engines not met before are not
    /// trusted unasked. A user without a home has neither file, and
    /// reaches only engines on this machine.
    pub fn for_user() -> NetConfig {
        NetConfig {
            identity: Identity::default_path(),
            known_engines: KnownEngines::default_path(),
            accept_new: false,
        }
    }
}
