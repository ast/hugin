use crate::{AsyncStream, ClientError, ServerEvent};
use futures_util::{SinkExt, StreamExt};
use hugin_proto::{
    ClientMsg, Endpoint, Frame, FrameCodec, Hello, ServerHello, Welcome, exchange_preamble,
};
use std::time::Duration;
use tokio::net::{TcpStream, UnixStream};
use tokio::time::timeout;
use tokio_util::codec::Framed;

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);

/// A connection to an engine, past the handshake.
pub struct Client {
    framed: Framed<Box<dyn AsyncStream>, FrameCodec>,
}

impl Client {
    /// Connects, performs the handshake and returns the engine's `Welcome`
    /// (client id and state snapshot).
    pub async fn connect(
        endpoint: &Endpoint,
        name: &str,
    ) -> Result<(Client, Welcome), ClientError> {
        let connect_error = |source| ClientError::Connect {
            endpoint: endpoint.to_string(),
            source,
        };
        let stream: Box<dyn AsyncStream> = match endpoint {
            Endpoint::Unix(path) => {
                Box::new(UnixStream::connect(path).await.map_err(connect_error)?)
            }
            Endpoint::Tcp(addr) => {
                let stream = TcpStream::connect(addr.as_str())
                    .await
                    .map_err(connect_error)?;
                stream.set_nodelay(true).map_err(connect_error)?;
                Box::new(stream)
            }
        };
        timeout(HANDSHAKE_TIMEOUT, Self::handshake(stream, name))
            .await
            .map_err(|_| ClientError::HandshakeTimeout)?
    }

    async fn handshake(
        mut stream: Box<dyn AsyncStream>,
        name: &str,
    ) -> Result<(Client, Welcome), ClientError> {
        exchange_preamble(&mut stream).await?;
        let mut framed = Framed::new(stream, FrameCodec::new());
        framed
            .send(Frame::control(&Hello {
                client_name: name.to_string(),
            })?)
            .await?;
        let reply = framed.next().await.ok_or(ClientError::Closed)??;
        match reply.decode_control::<ServerHello>()? {
            ServerHello::Welcome(welcome) => Ok((Client { framed }, *welcome)),
            ServerHello::Reject { reason } => Err(ClientError::Rejected(reason)),
        }
    }

    pub async fn send(&mut self, msg: &ClientMsg) -> Result<(), ClientError> {
        self.framed.send(Frame::control(msg)?).await?;
        Ok(())
    }

    /// Waits for the next message or media frame. `Ok(None)` means the engine
    /// closed the connection cleanly.
    pub async fn recv(&mut self) -> Result<Option<ServerEvent>, ClientError> {
        match self.framed.next().await {
            None => Ok(None),
            Some(Err(err)) => Err(err.into()),
            Some(Ok(Frame::Media(header, payload))) => {
                Ok(Some(ServerEvent::Media(header, payload)))
            }
            Some(Ok(frame @ Frame::Control(_))) => {
                Ok(Some(ServerEvent::Msg(frame.decode_control()?)))
            }
        }
    }
}
