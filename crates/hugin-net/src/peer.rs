use crate::PublicKey;
use std::net::SocketAddr;

/// The client at the other end of an accepted connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Peer {
    pub addr: SocketAddr,
    /// The key it proved to hold in the handshake.
    pub key: PublicKey,
}
