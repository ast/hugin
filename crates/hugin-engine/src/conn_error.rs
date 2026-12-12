use crate::EngineGone;
use hugin_proto::ProtoError;
use thiserror::Error;

/// Why a client connection ended abnormally.
#[derive(Debug, Error)]
pub enum ConnError {
    #[error(transparent)]
    Proto(#[from] ProtoError),
    #[error(transparent)]
    EngineGone(#[from] EngineGone),
    #[error("the client did not complete the handshake in time")]
    HandshakeTimeout,
    #[error("the client closed the connection during the handshake")]
    ClosedDuringHandshake,
    #[error("the client fell {0} state changes behind")]
    StateLagged(u64),
}

impl ConnError {
    /// True if the peer simply went away, as opposed to misbehaving.
    pub fn is_disconnect(&self) -> bool {
        use std::io::ErrorKind::{BrokenPipe, ConnectionReset, UnexpectedEof};
        match self {
            ConnError::Proto(ProtoError::Io(err)) => {
                matches!(err.kind(), BrokenPipe | ConnectionReset | UnexpectedEof)
            }
            ConnError::ClosedDuringHandshake => true,
            _ => false,
        }
    }
}
