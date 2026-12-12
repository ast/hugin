use crate::spectrum_sub::SpectrumSub;
use crate::{ConnError, EngineGone, EngineHandle};
use futures_util::{SinkExt, StreamExt};
use hugin_proto::{
    ClientMsg, Frame, FrameCodec, Hello, ServerHello, ServerMsg, StreamSpec, TimeAnchor, Welcome,
    exchange_preamble,
};
use hugin_types::{ClientId, StreamTime};
use std::collections::HashMap;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::mpsc;
use tokio::time::timeout;
use tokio_util::codec::Framed;

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);

/// Subscriptions one client may hold.
const MAX_SUBSCRIPTIONS: usize = 32;

/// Tells the controller that the client is gone, however the connection ends.
struct LeaveGuard {
    engine: EngineHandle,
    client: ClientId,
}

impl Drop for LeaveGuard {
    fn drop(&mut self) {
        self.engine.leave(self.client);
    }
}

/// Serves one client until it disconnects or an error ends the connection.
pub async fn run_connection<S>(mut stream: S, engine: EngineHandle) -> Result<(), ConnError>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    timeout(HANDSHAKE_TIMEOUT, exchange_preamble(&mut stream))
        .await
        .map_err(|_| ConnError::HandshakeTimeout)??;

    let mut framed = Framed::new(stream, FrameCodec::new());
    let hello: Hello = match timeout(HANDSHAKE_TIMEOUT, framed.next()).await {
        Err(_) => return Err(ConnError::HandshakeTimeout),
        Ok(None) => return Err(ConnError::ClosedDuringHandshake),
        Ok(Some(frame)) => frame?.decode_control()?,
    };

    let (direct_tx, mut direct_rx) = mpsc::unbounded_channel();
    let joined = engine.join(hello.client_name, direct_tx).await?;
    let client = joined.client_id;
    let _leave = LeaveGuard {
        engine: engine.clone(),
        client,
    };
    let mut events = joined.events;
    let mut rows = joined.rows;
    let mut spectrum_subs: HashMap<u32, SpectrumSub> = HashMap::new();

    let welcome = ServerHello::Welcome(Box::new(Welcome {
        client_id: client,
        engine_version: env!("CARGO_PKG_VERSION").to_string(),
        revision: joined.revision,
        snapshot: joined.snapshot,
        time: TimeAnchor::now(StreamTime::ZERO),
    }));
    framed.send(Frame::control(&welcome)?).await?;

    loop {
        tokio::select! {
            frame = framed.next() => {
                let Some(frame) = frame else { return Ok(()) };
                match frame?.decode_control::<ClientMsg>()? {
                    ClientMsg::Ping(value) => {
                        framed.send(Frame::control(&ServerMsg::Pong(value))?).await?;
                    }
                    ClientMsg::Subscribe { sub, spec } | ClientMsg::UpdateSub { sub, spec } => {
                        let result = match &spec {
                            StreamSpec::Spectrum { .. }
                                if spectrum_subs.len() >= MAX_SUBSCRIPTIONS
                                    && !spectrum_subs.contains_key(&sub) =>
                            {
                                Err(format!("at most {MAX_SUBSCRIPTIONS} subscriptions"))
                            }
                            StreamSpec::Spectrum { .. } => SpectrumSub::new(&spec).map(|(new, info)| {
                                spectrum_subs.insert(sub, new);
                                info
                            }),
                            StreamSpec::Audio { .. } => Err("audio is not implemented yet".to_string()),
                        };
                        framed.send(Frame::control(&ServerMsg::SubResult { sub, result })?).await?;
                    }
                    ClientMsg::Unsubscribe { sub } => {
                        spectrum_subs.remove(&sub);
                    }
                    msg => engine.client_msg(client, msg)?,
                }
            }
            row = rows.recv() => match row {
                Ok(row) => {
                    for (&sub, spectrum) in &mut spectrum_subs {
                        if let Some(frame) = spectrum.on_row(sub, &row) {
                            framed.send(frame).await?;
                        }
                    }
                }
                // Skipped rows only cost this client some waterfall lines.
                Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => return Err(EngineGone.into()),
            },
            event = events.recv() => match event {
                Ok(event) => {
                    let msg = ServerMsg::State {
                        rev: event.rev,
                        origin: event.origin,
                        change: event.change,
                    };
                    framed.send(Frame::control(&msg)?).await?;
                }
                // State changes cannot be skipped; the client must reconnect
                // and take a fresh snapshot.
                Err(RecvError::Lagged(missed)) => return Err(ConnError::StateLagged(missed)),
                Err(RecvError::Closed) => return Err(EngineGone.into()),
            },
            Some(msg) = direct_rx.recv() => {
                framed.send(Frame::control(&msg)?).await?;
            }
        }
    }
}
