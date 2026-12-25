use hugin_net::{Fingerprint, NetError};
use hugin_proto::ProtoError;
use std::path::PathBuf;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ClientError {
    #[error("could not connect to {endpoint}")]
    Connect {
        endpoint: String,
        source: std::io::Error,
    },
    #[error(transparent)]
    Proto(#[from] ProtoError),
    #[error(transparent)]
    Net(#[from] NetError),
    #[error(
        "the engine at {engine} shows the key {found}, not {pinned} as when it was first met. \
         Either another machine has taken its place, or the engine has a new key. \
         If the new key is right, remove the line for {engine} from {} and connect again",
        known_engines.display()
    )]
    EngineKeyChanged {
        engine: String,
        pinned: Fingerprint,
        found: Fingerprint,
        known_engines: PathBuf,
    },
    #[error("the engine rejected the connection: {0}")]
    Rejected(String),
    #[error("the engine did not answer the handshake in time")]
    HandshakeTimeout,
    #[error("the engine closed the connection")]
    Closed,
}
