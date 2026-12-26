use crate::Fingerprint;
use hugin_proto::ProtoError;
use std::net::SocketAddr;
use std::path::PathBuf;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum NetError {
    #[error("{}: {source}", path.display())]
    File {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("no home directory to keep {0} in")]
    NoHome(&'static str),
    #[error("{}: not a key hugin can use ({reason})", path.display())]
    BadIdentity { path: PathBuf, reason: String },
    #[error("not a public key: {0}")]
    BadPublicKey(String),
    #[error("{}, line {line}: {reason}", path.display())]
    BadKnownEngines {
        path: PathBuf,
        line: usize,
        reason: String,
    },
    #[error("{}, line {line}: {reason}", path.display())]
    BadAuthorizedKeys {
        path: PathBuf,
        line: usize,
        reason: String,
    },
    #[error("the other end's certificate carries no Ed25519 key: {0}")]
    BadCertificate(String),
    #[error("the other end's key is {found}, not {expected}")]
    KeyMismatch {
        expected: Fingerprint,
        found: Fingerprint,
    },
    #[error("could not listen on {addr}: {source}")]
    Bind {
        addr: SocketAddr,
        source: std::io::Error,
    },
    #[error("could not reach the engine at {addr}: {reason}")]
    Connect { addr: String, reason: String },
    #[error("gave up waiting for {0}")]
    Timeout(&'static str),
    #[error("{0}")]
    Closed(String),
    #[error("could not set up encryption: {0}")]
    Tls(String),
    #[error(transparent)]
    Proto(#[from] ProtoError),
}
