use crate::ClientError;
use hugin_net::{KnownEngines, PublicKey};
use std::path::PathBuf;

/// An engine that showed a key and of which nothing is remembered. Whether
/// it is the engine that was meant, only the user can say: by comparing
/// the key's fingerprint with the one the engine gives of itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownEngine {
    /// What the user called the engine: its address or its name.
    pub called: String,
    /// What its key is remembered under.
    pub label: String,
    pub key: PublicKey,
    pub known_engines: PathBuf,
}

impl UnknownEngine {
    /// Remembers the engine's key: from now on it is known, and one with
    /// another key in its place is refused.
    pub fn trust(&self) -> Result<(), ClientError> {
        let mut known = KnownEngines::load(&self.known_engines)?;
        if known.pinned(&self.label).is_none() {
            known.pin(&self.label, &self.key)?;
        }
        Ok(())
    }
}
