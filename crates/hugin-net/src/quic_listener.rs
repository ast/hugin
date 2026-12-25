use crate::quic_config::{quic, transport};
use crate::{HANDSHAKE_TIMEOUT, Identity, NetError, Peer, QuicCloser, ServerConn, tls};
use quinn::crypto::rustls::QuicServerConfig;
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::sync::{Mutex, mpsc};
use tokio::time::timeout;
use tracing::debug;

/// Where an engine takes clients from the network.
pub struct QuicListener {
    endpoint: quinn::Endpoint,
    local_addr: SocketAddr,
    /// Clients whose handshakes have succeeded.
    accepted: Mutex<mpsc::Receiver<(ServerConn, Peer)>>,
}

/// Clients through their handshakes that the engine has not taken yet.
const ACCEPTED_QUEUE: usize = 16;

impl QuicListener {
    /// Must be called within a tokio runtime.
    pub fn bind(addr: SocketAddr, identity: &Identity) -> Result<QuicListener, NetError> {
        let crypto = QuicServerConfig::try_from(tls::server_config(identity)?).map_err(quic)?;
        let mut config = quinn::ServerConfig::with_crypto(Arc::new(crypto));
        config.transport_config(transport());
        let bind = |source| NetError::Bind { addr, source };
        let endpoint = quinn::Endpoint::server(config, addr).map_err(bind)?;
        let local_addr = endpoint.local_addr().map_err(bind)?;
        let (tx, accepted) = mpsc::channel(ACCEPTED_QUEUE);
        tokio::spawn(take_clients(endpoint.clone(), tx));
        Ok(QuicListener {
            endpoint,
            local_addr,
            accepted: Mutex::new(accepted),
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
        self.accepted.lock().await.recv().await
    }
}

/// Takes clients as they come, each handshake by itself and within its
/// time: one that hangs or fails is its own affair, and holds up nobody.
async fn take_clients(endpoint: quinn::Endpoint, accepted: mpsc::Sender<(ServerConn, Peer)>) {
    while let Some(incoming) = endpoint.accept().await {
        let accepted = accepted.clone();
        tokio::spawn(async move {
            let addr = incoming.remote_address();
            let connection = match timeout(HANDSHAKE_TIMEOUT, incoming).await {
                Ok(Ok(connection)) => connection,
                Ok(Err(err)) => return debug!(%addr, %err, "handshake failed"),
                Err(_) => return debug!(%addr, "handshake took too long"),
            };
            match tls::peer_key(&connection) {
                Ok(key) => {
                    let _ = accepted
                        .send((ServerConn::quic(connection), Peer { addr, key }))
                        .await;
                }
                Err(err) => {
                    debug!(%addr, %err, "client without a usable key");
                    connection.close(crate::link::CLOSED_BROKEN, b"no usable key");
                }
            }
        });
    }
}

impl Drop for QuicListener {
    fn drop(&mut self) {
        self.endpoint
            .close(crate::link::CLOSED_BY_US, b"engine stopped");
    }
}
