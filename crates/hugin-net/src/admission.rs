use crate::{AuthorizedKeys, Grant, PublicKey};
use hugin_proto::Access;

/// Whom an engine lets in from the network.
#[derive(Debug)]
pub enum Admission {
    /// Whoever reaches it, with full control: for a network that is
    /// one's own, and for tests.
    Anyone,
    /// The keys in a list, each for what the list says.
    Listed(AuthorizedKeys),
}

impl Admission {
    /// What `key` may do here, or else what to tell the client that
    /// showed it: which key it is and how it is let in.
    pub fn admit(&self, key: &PublicKey) -> Result<Grant, String> {
        match self {
            Admission::Anyone => Ok(Grant {
                name: "anyone".to_string(),
                access: Access::Control,
            }),
            Admission::Listed(keys) => keys.grant(key).ok_or_else(|| {
                format!(
                    "this engine does not know the key {}. To be let in, have the line \
                     '{} NAME' added to {} on the engine's machine \
                     (with ' listen' after the name to listen only)",
                    key.fingerprint(),
                    key.to_text(),
                    keys.path().display()
                )
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anyone_means_anyone_with_full_control() {
        let grant = Admission::Anyone.admit(&PublicKey([1; 32])).unwrap();
        assert_eq!(grant.access, Access::Control);
    }

    #[test]
    fn an_unknown_key_is_told_what_to_add() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("authorized_keys");
        let key = PublicKey([9; 32]);
        let admission = Admission::Listed(AuthorizedKeys::load(&path).unwrap());
        let reason = admission.admit(&key).unwrap_err();
        assert!(reason.contains(&key.fingerprint().to_string()), "{reason}");
        assert!(reason.contains(&key.to_text()), "{reason}");
        assert!(reason.contains(path.to_str().unwrap()), "{reason}");
    }
}
