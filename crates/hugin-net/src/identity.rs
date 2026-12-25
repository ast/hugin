use crate::{NetError, PublicKey};
use rustls_pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use std::fs;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

/// The key that says who an engine or a client is, with the certificate
/// that carries its public half through the TLS handshake. Made once and
/// kept in a file only its owner can read.
pub struct Identity {
    key_pair: rcgen::KeyPair,
    certificate: CertificateDer<'static>,
    public_key: PublicKey,
}

impl Identity {
    /// A new key, kept nowhere.
    pub fn generate() -> Identity {
        let key_pair = rcgen::KeyPair::generate_for(&rcgen::PKCS_ED25519)
            .expect("an Ed25519 key can always be made");
        Identity::of(key_pair).expect("a key just made signs its certificate")
    }

    fn of(key_pair: rcgen::KeyPair) -> Result<Identity, String> {
        // The certificate is only the envelope TLS wants around the key;
        // the other end reads the key out of it and nothing more. It is
        // signed anew each time the key is loaded.
        let certificate = rcgen::CertificateParams::new(vec!["hugin".to_string()])
            .and_then(|params| params.self_signed(&key_pair))
            .map_err(|err| err.to_string())?;
        let certificate = certificate.der().clone();
        let public_key = PublicKey::from_certificate(&certificate)
            .map_err(|_| "it is not an Ed25519 key".to_string())?;
        Ok(Identity {
            key_pair,
            certificate,
            public_key,
        })
    }

    /// The key in `path`, made and written there if there is none yet.
    pub fn load_or_create(path: &Path) -> Result<Identity, NetError> {
        let file = |source| NetError::File {
            path: path.to_path_buf(),
            source,
        };
        match fs::read_to_string(path) {
            Ok(pem) => rcgen::KeyPair::from_pem(&pem)
                .map_err(|err| err.to_string())
                .and_then(Identity::of)
                .map_err(|reason| NetError::BadIdentity {
                    path: path.to_path_buf(),
                    reason,
                }),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                let identity = Identity::generate();
                if let Some(dir) = path.parent() {
                    fs::DirBuilder::new()
                        .recursive(true)
                        .mode(0o700)
                        .create(dir)
                        .map_err(file)?;
                }
                // Never readable by others, not even for a moment.
                let mut out = fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .mode(0o600)
                    .open(path)
                    .map_err(file)?;
                out.write_all(identity.key_pair.serialize_pem().as_bytes())
                    .map_err(file)?;
                Ok(identity)
            }
            Err(err) => Err(file(err)),
        }
    }

    /// Where a user's key is kept: `~/.local/state/hugin/identity.key`.
    pub fn default_path() -> PathBuf {
        let state = std::env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| {
                std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state"))
            })
            .unwrap_or_else(std::env::temp_dir);
        state.join("hugin").join("identity.key")
    }

    pub fn public_key(&self) -> PublicKey {
        self.public_key
    }

    pub fn certificate(&self) -> CertificateDer<'static> {
        self.certificate.clone()
    }

    pub fn private_key(&self) -> PrivateKeyDer<'static> {
        PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(self.key_pair.serialize_der()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PublicKey;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn the_certificate_carries_the_key() {
        let identity = Identity::generate();
        let from_certificate = PublicKey::from_certificate(&identity.certificate()).unwrap();
        assert_eq!(from_certificate, identity.public_key());
        assert_ne!(identity.public_key(), Identity::generate().public_key());
    }

    #[test]
    fn a_key_is_made_once_and_kept_private() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state").join("identity.key");
        let first = Identity::load_or_create(&path).unwrap();
        let again = Identity::load_or_create(&path).unwrap();
        assert_eq!(first.public_key(), again.public_key());
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn a_file_that_is_no_key_is_an_error_and_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("identity.key");
        std::fs::write(&path, "nothing of the kind").unwrap();
        assert!(Identity::load_or_create(&path).is_err());
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "nothing of the kind"
        );
    }
}
