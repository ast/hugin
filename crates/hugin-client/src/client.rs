use crate::{ClientError, NetConfig, ServerEvent};
use hugin_net::{
    ClientConn, HANDSHAKE_TIMEOUT, Identity, Known, KnownEngines, LinkStats, PublicKey, Trust,
};
use hugin_proto::{ClientMsg, Endpoint, Frame, Hello, ServerHello, Welcome};
use tokio::net::UnixStream;
use tokio::time::timeout;

/// A connection to an engine, past the handshake.
pub struct Client {
    conn: ClientConn,
    engine_key: Option<PublicKey>,
    met_now: bool,
}

impl Client {
    /// Connects, performs the handshake and returns the engine's `Welcome`
    /// (client id and state snapshot). An engine on another machine is met
    /// with the user's own key and list of known engines.
    pub async fn connect(
        endpoint: &Endpoint,
        name: &str,
    ) -> Result<(Client, Welcome), ClientError> {
        Self::connect_with(endpoint, name, &NetConfig::for_user()).await
    }

    /// Connects to an engine given by address or by name; one given by
    /// name is looked for on the local network for up to `within`.
    pub async fn connect_to(
        engine: &crate::EngineRef,
        name: &str,
        within: std::time::Duration,
        config: &NetConfig,
    ) -> Result<(Client, Welcome), ClientError> {
        match engine {
            crate::EngineRef::At(endpoint) => Self::connect_with(endpoint, name, config).await,
            crate::EngineRef::Named(engine) => {
                let endpoint = crate::reconnect::lookup(engine.clone(), within).await?;
                Self::connect_named(&endpoint, engine, name, config).await
            }
        }
    }

    /// Connects to the engine that announces itself as `engine` and was
    /// found at `endpoint`. Its key is remembered under the name, not the
    /// address, which anyone on the network can answer a search with: an
    /// engine of that name with another key than last time is refused
    /// wherever it is, and the same engine is known again wherever it
    /// has moved.
    pub async fn connect_named(
        endpoint: &Endpoint,
        engine: &str,
        name: &str,
        config: &NetConfig,
    ) -> Result<(Client, Welcome), ClientError> {
        let known_as = Some((KnownEngines::name_label(engine), engine.to_string()));
        Self::connect_known_as(endpoint, known_as, name, config).await
    }

    /// As `connect`, with the key and the list of known engines in the
    /// places `config` says.
    ///
    /// An engine met for the first time under its address is remembered
    /// with the key it showed if `config.accept_new` says so; if not, the
    /// connection ends there, before anything is said to the engine, with
    /// `ClientError::UnknownEngine`. One that shows another key than last time
    /// is refused: the address has been taken by another machine, or the
    /// engine has lost its key, and only the user can tell which.
    pub async fn connect_with(
        endpoint: &Endpoint,
        name: &str,
        config: &NetConfig,
    ) -> Result<(Client, Welcome), ClientError> {
        Self::connect_known_as(endpoint, None, name, config).await
    }

    /// `known_as` is what the engine's key is remembered under and what
    /// the engine is called when its key is another; its address if none.
    async fn connect_known_as(
        endpoint: &Endpoint,
        known_as: Option<(String, String)>,
        name: &str,
        config: &NetConfig,
    ) -> Result<(Client, Welcome), ClientError> {
        let (conn, engine_key, met_now) = match endpoint {
            Endpoint::Unix(path) => {
                let stream =
                    UnixStream::connect(path)
                        .await
                        .map_err(|source| ClientError::Connect {
                            endpoint: endpoint.to_string(),
                            source,
                        })?;
                (ClientConn::over_stream(stream).await?, None, false)
            }
            Endpoint::Quic(addr) => {
                let identity = Identity::load_or_create(&config.identity)?;
                let mut known = KnownEngines::load(&config.known_engines)?;
                let (label, called) = known_as.unwrap_or_else(|| (addr.clone(), addr.clone()));
                let trust = match known.pinned(&label) {
                    Some(key) => Trust::Pinned(key),
                    None => Trust::Any,
                };
                let (conn, key) = ClientConn::connect_quic(addr, &identity, trust)
                    .await
                    .map_err(|err| match err {
                        hugin_net::NetError::KeyMismatch { expected, found } => {
                            ClientError::EngineKeyChanged {
                                engine: called.clone(),
                                pinned: expected,
                                found,
                                known_engines: config.known_engines.clone(),
                            }
                        }
                        other => other.into(),
                    })?;
                let met_now = known.check(&label, &key) == Known::New;
                if met_now && !config.accept_new {
                    return Err(ClientError::UnknownEngine(Box::new(crate::UnknownEngine {
                        called,
                        label,
                        key,
                        known_engines: config.known_engines.clone(),
                    })));
                }
                if met_now {
                    known.pin(&label, &key)?;
                }
                (conn, Some(key), met_now)
            }
        };
        let mut client = Client {
            conn,
            engine_key,
            met_now,
        };
        let welcome = timeout(HANDSHAKE_TIMEOUT, client.handshake(name))
            .await
            .map_err(|_| ClientError::HandshakeTimeout)??;
        Ok((client, welcome))
    }

    async fn handshake(&mut self, name: &str) -> Result<Welcome, ClientError> {
        let hello = Hello {
            client_name: name.to_string(),
        };
        self.conn.send(&Frame::control(&hello)?).await?;
        let reply = self.conn.recv().await.ok_or(ClientError::Closed)??;
        match reply.decode_control::<ServerHello>()? {
            ServerHello::Welcome(welcome) => Ok(*welcome),
            ServerHello::Reject { reason } => Err(ClientError::Rejected(reason)),
        }
    }

    /// The key of an engine on another machine; `None` for a local one.
    pub fn engine_key(&self) -> Option<PublicKey> {
        self.engine_key
    }

    /// True when this engine was met for the first time just now, and its
    /// key taken on trust.
    pub fn met_now(&self) -> bool {
        self.met_now
    }

    /// How the link is doing. `None` for an engine on this machine.
    pub fn link_stats(&self) -> Option<LinkStats> {
        self.conn.link().stats()
    }

    pub async fn send(&mut self, msg: &ClientMsg) -> Result<(), ClientError> {
        self.conn.send(&Frame::control(msg)?).await?;
        Ok(())
    }

    /// Waits for the next message or media frame. `Ok(None)` means the engine
    /// closed the connection cleanly.
    pub async fn recv(&mut self) -> Result<Option<ServerEvent>, ClientError> {
        match self.conn.recv().await {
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
