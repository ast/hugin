use crate::PublicKey;

/// What is remembered of an engine that shows a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Known {
    /// The key it showed last time.
    Same,
    /// Never met under this address.
    New,
    /// Another key than the one remembered: another machine has taken the
    /// address, or the engine has lost its key.
    Changed { pinned: PublicKey },
}
