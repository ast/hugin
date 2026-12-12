use hugin_proto::ProtoError;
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
    #[error("the engine rejected the connection: {0}")]
    Rejected(String),
    #[error("the engine did not answer the handshake in time")]
    HandshakeTimeout,
    #[error("the engine closed the connection")]
    Closed,
}
