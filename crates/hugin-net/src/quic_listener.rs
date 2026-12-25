use crate::quic_config::{quic, transport};
use crate::{Identity, NetError, Peer, QuicCloser, ServerConn, tls};
use quinn::crypto::rustls::QuicServerConfig;
use std::net::SocketAddr;
use std::sync::Arc;
use tracing::debug;

/// Where an engine takes clients from the network.
pub struct QuicListener {
    endpoint: quinn::Endpoint,
    local_addr: SocketAddr,
}

impl QuicListener {
    /// Must be called within a tokio runtime.
    pub fn bind(addr: SocketAddr, identity: &Identity) -> Result<QuicListener, NetError> {
        let crypto = QuicServerConfig::try_from(tls::server_config(identity)?).map_err(quic)?;
        let mut config = quinn::ServerConfig::with_crypto(Arc::new(crypto));
        config.transport_config(transport());
        let bind = |source| NetError::Bind { addr, source };
        let endpoint = quinn::Endpoint::server(config, addr).map_err(bind)?;
        let local_addr = endpoint.local_addr().map_err(bind)?;
        Ok(QuicListener {
            endpoint,
            local_addr,
        })
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    /// A handle for closing the listener and its connections in an
    /// orderly way, when the engine stops.
    pub fn closer(&self) -> QuicCloser {
        QuicCloser {
            endpoint: self.endpoint.clone(),
        }
    }

    /// The next client whose handshake succeeds. `None` when the listener
    /// has been closed.
    pub async fn accept(&self) -> Option<(ServerConn, Peer)> {
        loop {
            let incoming = self.endpoint.accept().await?;
            let addr = incoming.remote_address();
            // One that fails is its own affair, not the listener's.
            let connection = match incoming.await {
                Ok(connection) => connection,
                Err(err) => {
                    debug!(%addr, %err, "handshake failed");
                    continue;
                }
            };
            match tls::peer_key(&connection) {
                Ok(key) => return Some((ServerConn::quic(connection), Peer { addr, key })),
                Err(err) => {
                    debug!(%addr, %err, "client without a usable key");
                    connection.close(crate::link::CLOSED_BROKEN, b"no usable key");
                }
            }
        }
    }
}

impl Drop for QuicListener {
    fn drop(&mut self) {
        self.endpoint
            .close(crate::link::CLOSED_BY_US, b"engine stopped");
    }
}
