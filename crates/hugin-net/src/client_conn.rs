use crate::frame_reader::BoxedRead;
use crate::link::CLOSED_BY_US;
use crate::quic_config::{HANDSHAKE_TIMEOUT, quic, transport};
use crate::{Identity, Link, NetError, PublicKey, Trust, tls};
use futures_util::stream::FuturesUnordered;
use futures_util::{SinkExt, StreamExt};
use hugin_proto::{Frame, FrameCodec, read_preamble, write_preamble};
use quinn::crypto::rustls::QuicClientConfig;
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::timeout;
use tokio_util::codec::{FramedRead, FramedWrite};

type BoxedWrite = Box<dyn AsyncWrite + Send + Unpin>;
type Incoming = mpsc::Sender<Result<Frame, NetError>>;

/// Frames from the engine that may wait for the client to take them.
/// When it is full the streams wait, and the engine sees its lanes fill;
/// datagrams are dropped.
const INCOMING_QUEUE: usize = 64;

/// A client's connection to its engine, past the exchange of protocol
/// versions. What the engine sends on its three lanes comes out of `recv`
/// as one sequence; only within a lane is the order the engine's.
pub struct ClientConn {
    control: FramedWrite<BoxedWrite, FrameCodec>,
    incoming: mpsc::Receiver<Result<Frame, NetError>>,
    link: Link,
    /// The end has been reported.
    ended: bool,
    readers: Vec<JoinHandle<()>>,
    /// Kept so that closing has an endpoint to be sent from.
    _endpoint: Option<quinn::Endpoint>,
}

impl ClientConn {
    /// Over one stream of bytes, as a Unix socket is.
    pub async fn over_stream<S>(stream: S) -> Result<ClientConn, NetError>
    where
        S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
    {
        let (read, write) = tokio::io::split(stream);
        let (mut read, mut write): (BoxedRead, BoxedWrite) = (Box::new(read), Box::new(write));
        timeout(HANDSHAKE_TIMEOUT, async {
            write_preamble(&mut write).await?;
            read_preamble(&mut read).await
        })
        .await
        .map_err(|_| NetError::Timeout("the engine to say what protocol it speaks"))??;

        let (tx, incoming) = mpsc::channel(INCOMING_QUEUE);
        let readers = vec![tokio::spawn(read_frames(read, tx))];
        Ok(ClientConn {
            control: FramedWrite::new(write, FrameCodec::new()),
            incoming,
            link: Link::local(),
            ended: false,
            readers,
            _endpoint: None,
        })
    }

    /// Over QUIC to `addr` (`host:port`). Returns the engine's key with
    /// the connection, for the caller to remember or compare.
    pub async fn connect_quic(
        addr: &str,
        identity: &Identity,
        trust: Trust,
    ) -> Result<(ClientConn, PublicKey), NetError> {
        let unreachable = |reason: String| NetError::Connect {
            addr: addr.to_string(),
            reason,
        };
        let remotes: Vec<SocketAddr> = tokio::net::lookup_host(addr)
            .await
            .map_err(|err| unreachable(err.to_string()))?
            .collect();
        if remotes.is_empty() {
            return Err(unreachable("the name has no address".into()));
        }
        // A name may have several addresses (`localhost` is two), and the
        // engine may be listening on one of them only: all are tried at
        // once, and the first to answer is the one used.
        let mut attempts: FuturesUnordered<_> = remotes
            .iter()
            .map(|&remote| Self::connect_addr(remote, identity, trust))
            .collect();
        let tried = || {
            let tried: Vec<String> = remotes.iter().map(SocketAddr::to_string).collect();
            tried.join(", ")
        };
        let raced = timeout(HANDSHAKE_TIMEOUT, async {
            let mut last = None;
            while let Some(attempt) = attempts.next().await {
                match attempt {
                    Ok(connected) => return Ok(connected),
                    // An engine that is not the one expected is the
                    // answer, whatever the other addresses say.
                    Err(err @ NetError::KeyMismatch { .. }) => return Err(err),
                    Err(err) => last = Some(err),
                }
            }
            Err(last.expect("at least one address was tried"))
        })
        .await;
        let (endpoint, connection, key) = match raced {
            Ok(Ok(connected)) => connected,
            Ok(Err(NetError::Connect { reason, .. })) => {
                return Err(unreachable(format!("{reason} (tried {})", tried())));
            }
            Ok(Err(err)) => return Err(err),
            Err(_) => return Err(unreachable(format!("no answer from {}", tried()))),
        };
        drop(attempts);
        timeout(HANDSHAKE_TIMEOUT, Self::open(endpoint, connection, key))
            .await
            .map_err(|_| unreachable("no answer".into()))?
    }

    /// The QUIC handshake with the engine at one address.
    async fn connect_addr(
        remote: SocketAddr,
        identity: &Identity,
        trust: Trust,
    ) -> Result<(quinn::Endpoint, quinn::Connection, PublicKey), NetError> {
        let unreachable = |reason: String| NetError::Connect {
            addr: remote.to_string(),
            reason,
        };
        let (config, verifier) = tls::client_config(identity, trust)?;
        let crypto = QuicClientConfig::try_from(config).map_err(quic)?;
        let mut config = quinn::ClientConfig::new(Arc::new(crypto));
        config.transport_config(transport());

        let local: SocketAddr = if remote.is_ipv4() {
            ([0, 0, 0, 0], 0).into()
        } else {
            ([0u16; 8], 0).into()
        };
        let endpoint =
            quinn::Endpoint::client(local).map_err(|err| unreachable(err.to_string()))?;
        let connection = endpoint
            .connect_with(config, remote, tls::SERVER_NAME)
            .map_err(|err| unreachable(err.to_string()))?
            .await
            .map_err(|err| match (verifier.refused(), trust) {
                (Some(found), Trust::Pinned(expected)) => NetError::KeyMismatch {
                    expected: expected.fingerprint(),
                    found: found.fingerprint(),
                },
                _ => unreachable(err.to_string()),
            })?;
        let key = tls::peer_key(&connection)?;
        Ok((endpoint, connection, key))
    }

    /// The control stream and the preambles, on a connection made.
    async fn open(
        endpoint: quinn::Endpoint,
        connection: quinn::Connection,
        key: PublicKey,
    ) -> Result<(ClientConn, PublicKey), NetError> {
        // Speaking first is what opens the control stream.
        let closed = |err: quinn::ConnectionError| NetError::Closed(err.to_string());
        let (mut write, mut read) = connection.open_bi().await.map_err(closed)?;
        write_preamble(&mut write).await?;
        read_preamble(&mut read).await?;

        let (tx, incoming) = mpsc::channel(INCOMING_QUEUE);
        let readers = vec![
            tokio::spawn(read_frames(Box::new(read), tx.clone())),
            tokio::spawn(read_streams(connection.clone(), tx.clone())),
            tokio::spawn(read_datagrams(connection.clone(), tx)),
        ];
        let conn = ClientConn {
            control: FramedWrite::new(Box::new(write), FrameCodec::new()),
            incoming,
            link: Link::quic(connection),
            ended: false,
            readers,
            _endpoint: Some(endpoint),
        };
        Ok((conn, key))
    }

    /// Sends a control frame.
    pub async fn send(&mut self, frame: &Frame) -> Result<(), NetError> {
        Ok(self.control.send(frame.clone()).await?)
    }

    /// The next frame from the engine, whatever lane it came on. When the
    /// connection ends, why it did comes as a last error where that is
    /// known, and then `None`.
    pub async fn recv(&mut self) -> Option<Result<Frame, NetError>> {
        if self.ended {
            return None;
        }
        match self.incoming.recv().await {
            Some(Ok(frame)) => Some(Ok(frame)),
            end => {
                self.ended = true;
                // What a stream says of its end is the transport's; what
                // the connection says is why.
                match self.link.close_reason() {
                    Some(why) => Some(Err(NetError::Closed(why))),
                    None => end,
                }
            }
        }
    }

    pub fn link(&self) -> &Link {
        &self.link
    }
}

impl Drop for ClientConn {
    fn drop(&mut self) {
        self.link.close("closed by the client");
        for reader in &self.readers {
            reader.abort();
        }
    }
}

/// Frames of one stream, in order, for as long as the client takes them.
async fn read_frames(read: BoxedRead, incoming: Incoming) {
    let mut frames = FramedRead::new(read, FrameCodec::new());
    while let Some(frame) = frames.next().await {
        let failed = frame.is_err();
        if incoming.send(frame.map_err(NetError::from)).await.is_err() || failed {
            return;
        }
    }
}

/// The streams the engine opens for media. What each carries is in its
/// frames; the byte it starts with is for a reader that wants to know
/// before reading on.
async fn read_streams(connection: quinn::Connection, incoming: Incoming) {
    while let Ok(mut stream) = connection.accept_uni().await {
        let incoming = incoming.clone();
        tokio::spawn(async move {
            if stream.read_u8().await.is_ok() {
                read_frames(Box::new(stream), incoming).await;
            }
        });
    }
}

/// Audio packets. A client that is not keeping up loses them here, as it
/// would have lost them on the way.
async fn read_datagrams(connection: quinn::Connection, incoming: Incoming) {
    while let Ok(datagram) = connection.read_datagram().await {
        if let Ok(frame) = Frame::from_datagram(datagram) {
            let _ = incoming.try_send(Ok(frame));
        }
    }
    let _ = CLOSED_BY_US;
}
