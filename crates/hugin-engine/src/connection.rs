use crate::leave_guard::LeaveGuard;
use crate::subscriptions::Subscriptions;
use crate::{ConnError, EngineGone, EngineHandle};
use hugin_net::{FrameReader, Grant, HANDSHAKE_TIMEOUT, Lanes, ServerConn};
use hugin_proto::{ClientMsg, Frame, Hello, ServerHello, ServerMsg, Welcome};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::mpsc;
use tokio::sync::mpsc::error::TrySendError;
use tokio::time::timeout;

/// Answers from the controller that may wait for the connection's loop.
/// The loop passes on no more questions than this at a time, so the
/// queue is never full and no answer is lost.
pub const DIRECT_QUEUE: usize = 64;

/// Puts a control message in its lane. The lane is never waited for: a
/// client that many messages behind is not coming back by itself, and is
/// better off connecting anew and taking a fresh snapshot.
pub(crate) fn control<T: serde::Serialize>(lanes: &Lanes, msg: &T) -> Result<(), ConnError> {
    match lanes.control.try_send(Frame::control(msg)?) {
        Ok(()) => Ok(()),
        Err(TrySendError::Full(_)) => Err(ConnError::ControlBacklog),
        Err(TrySendError::Closed(_)) => Err(ConnError::Closed),
    }
}

/// Serves one client until it disconnects or an error ends the connection.
///
/// The loop waits for no socket. What is sent waits in the connection's
/// lanes, each written by a task of its own, so a client that is slow to
/// read holds up neither its own pings nor anybody else. The loop does
/// reduce each spectrum row to the client's columns itself
/// (`Subscriptions::on_row`).
///
/// `admitted` is what the client may do here, or else why it is not let
/// in: that is its answer to `Hello`, and the end of the connection.
pub async fn run_connection(
    conn: ServerConn,
    engine: EngineHandle,
    admitted: Result<Grant, String>,
) -> Result<(), ConnError> {
    let (reader, lanes, link) = conn.start().await?;
    let ended = serve(reader, lanes, engine, admitted).await;
    // A client that is let go is told so, and its connection is closed
    // whether or not it is taking what it was sent.
    if let Err(err) = &ended {
        link.close(&err.to_string());
    }
    ended
}

async fn serve(
    mut reader: FrameReader,
    lanes: Lanes,
    engine: EngineHandle,
    admitted: Result<Grant, String>,
) -> Result<(), ConnError> {
    let hello: Hello = match timeout(HANDSHAKE_TIMEOUT, reader.next()).await {
        Err(_) => return Err(ConnError::HandshakeTimeout),
        Ok(None) => return Err(ConnError::ClosedDuringHandshake),
        Ok(Some(frame)) => frame?.decode_control()?,
    };

    let grant = match admitted {
        Ok(grant) => grant,
        // Said in the control lane, which is let run out before the
        // connection is closed: the client gets to read it.
        Err(reason) => return control(&lanes, &ServerHello::Reject { reason }),
    };

    let (direct_tx, mut direct_rx) = mpsc::channel(DIRECT_QUEUE);
    let joined = engine
        .join(hello.client_name, grant.access, direct_tx)
        .await?;
    let client = joined.client_id;
    let _leave = LeaveGuard {
        engine: engine.clone(),
        client,
    };
    let mut events = joined.events;
    let mut rows = joined.rows;
    let counters = joined.counters;
    let mut subs = Subscriptions::default();

    let welcome = ServerHello::Welcome(Box::new(Welcome {
        client_id: client,
        engine_version: env!("CARGO_PKG_VERSION").to_string(),
        revision: joined.revision,
        snapshot: joined.snapshot,
        demods: joined.demods,
        access: grant.access,
    }));
    control(&lanes, &welcome)?;

    // Questions passed to the controller that it has not answered yet,
    // never more than `DIRECT_QUEUE`.
    let mut unanswered = 0usize;

    loop {
        tokio::select! {
            biased;

            Some(msg) = direct_rx.recv() => {
                unanswered = unanswered.saturating_sub(1);
                control(&lanes, &msg)?;
            }
            event = events.recv() => match event {
                Ok(event) => {
                    let msg = ServerMsg::State {
                        rev: event.rev,
                        origin: event.origin,
                        change: event.change,
                    };
                    control(&lanes, &msg)?;
                }
                // State changes cannot be skipped; the client must reconnect
                // and take a fresh snapshot.
                Err(RecvError::Lagged(missed)) => return Err(ConnError::StateLagged(missed)),
                Err(RecvError::Closed) => return Err(EngineGone.into()),
            },
            frame = reader.next(), if unanswered < DIRECT_QUEUE => {
                let Some(frame) = frame else { return Ok(()) };
                match frame?.decode_control::<ClientMsg>()? {
                    ClientMsg::Ping(value) => control(&lanes, &ServerMsg::Pong(value))?,
                    ClientMsg::Subscribe { sub, spec } | ClientMsg::UpdateSub { sub, spec } => {
                        let result = subs.set(sub, &spec, &engine, &lanes, &counters).await?;
                        control(&lanes, &ServerMsg::SubResult { sub, result })?;
                    }
                    ClientMsg::Unsubscribe { sub } => subs.remove(sub),
                    // Each of these is answered once by the controller.
                    ClientMsg::Cmd { req, cmd } => {
                        unanswered += 1;
                        engine.cmd(client, req, cmd)?;
                    }
                    ClientMsg::Stats { req } => {
                        unanswered += 1;
                        engine.stats(client, req)?;
                    }
                }
            }
            row = rows.recv() => match row {
                Ok(row) => subs.on_row(&row, &lanes, &counters)?,
                Err(RecvError::Lagged(missed)) => subs.on_rows_lost(missed, &lanes, &counters)?,
                Err(RecvError::Closed) => return Err(EngineGone.into()),
            },
        }
    }
}
