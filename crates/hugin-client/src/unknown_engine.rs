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
    /// Whether `fingerprint` is that of the key this engine showed: what
    /// an answer to "trust it?" must say, to be an answer about this
    /// engine and not another.
    pub fn shows(&self, fingerprint: &str) -> bool {
        self.key.fingerprint().to_string() == fingerprint.trim()
    }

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_is_about_the_key_it_names() {
        let unknown = UnknownEngine {
            called: "shack".into(),
            label: "name:shack".into(),
            key: PublicKey([1; 32]),
            known_engines: PathBuf::from("/nowhere"),
        };
        assert!(unknown.shows(&PublicKey([1; 32]).fingerprint().to_string()));
        assert!(!unknown.shows(&PublicKey([2; 32]).fingerprint().to_string()));
        assert!(!unknown.shows(""));
    }
}
