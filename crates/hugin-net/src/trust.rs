use crate::PublicKey;

/// Which engine a client is willing to talk to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trust {
    /// Only the one with this key.
    Pinned(PublicKey),
    /// Whichever answers; its key is reported, to be remembered.
    Any,
}
