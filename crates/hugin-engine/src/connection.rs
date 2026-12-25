use crate::audio_sub::AudioSub;
use crate::spectrum_sub::SpectrumSub;
use crate::{ClientCounters, ConnError, EngineGone, EngineHandle};
use hugin_net::{FrameReader, Grant, HANDSHAKE_TIMEOUT, Lanes, ServerConn};
use hugin_proto::{ClientMsg, Frame, Hello, ServerHello, ServerMsg, StreamSpec, SubInfo, Welcome};
use hugin_types::ClientId;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::mpsc;
use tokio::sync::mpsc::error::TrySendError;
use tokio::time::timeout;

/// Subscriptions one client may hold.
const MAX_SUBSCRIPTIONS: usize = 32;

/// Answers from the controller that may wait for the connection's loop.
/// The loop passes on no more questions than this at a time, so the
/// queue is never full and no answer is lost.
pub const DIRECT_QUEUE: usize = 64;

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

/// A client's subscriptions, by the id the client chose.
#[derive(Default)]
struct Subscriptions {
    spectrum: HashMap<u32, SpectrumSub>,
    audio: HashMap<u32, AudioSub>,
}

impl Subscriptions {
    fn remove(&mut self, sub: u32) {
        self.spectrum.remove(&sub);
        self.audio.remove(&sub);
    }

    /// Creates or replaces a subscription.
    async fn set(
        &mut self,
        sub: u32,
        spec: &StreamSpec,
        engine: &EngineHandle,
        media: &mpsc::Sender<Frame>,
        counters: &Arc<ClientCounters>,
    ) -> Result<Result<SubInfo, String>, EngineGone> {
        let known = self.spectrum.contains_key(&sub) || self.audio.contains_key(&sub);
        if !known && self.spectrum.len() + self.audio.len() >= MAX_SUBSCRIPTIONS {
            return Ok(Err(format!("at most {MAX_SUBSCRIPTIONS} subscriptions")));
        }
        Ok(match spec {
            StreamSpec::Spectrum { .. } => SpectrumSub::new(spec).map(|(new, info)| {
                self.remove(sub);
                self.spectrum.insert(sub, new);
                info
            }),
            StreamSpec::Audio { channel, codec } => match engine.audio(*channel).await? {
                None => Err(format!("there is no channel {channel}")),
                Some(packets) => {
                    AudioSub::start(sub, *codec, packets, media.clone(), Arc::clone(counters)).map(
                        |(new, info)| {
                            self.remove(sub);
                            self.audio.insert(sub, new);
                            info
                        },
                    )
                }
            },
        })
    }
}

/// Puts a control message in its lane. The lane is never waited for: a
/// client that many messages behind is not coming back by itself, and is
/// better off connecting anew and taking a fresh snapshot.
fn control<T: serde::Serialize>(lanes: &Lanes, msg: &T) -> Result<(), ConnError> {
    match lanes.control.try_send(Frame::control(msg)?) {
        Ok(()) => Ok(()),
        Err(TrySendError::Full(_)) => Err(ConnError::ControlBacklog),
        Err(TrySendError::Closed(_)) => Err(ConnError::Closed),
    }
}

/// Serves one client until it disconnects or an error ends the connection.
///
/// The loop only moves messages between queues. What is sent waits in the
/// connection's lanes, each written by a task of its own, so a client that
/// is slow to read holds up neither its own pings nor anybody else.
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
    // Rows a subscription has missed that its client has not been told of.
    let mut untold: HashMap<u32, u64> = HashMap::new();

    let welcome = ServerHello::Welcome(Box::new(Welcome {
        client_id: client,
        engine_version: env!("CARGO_PKG_VERSION").to_string(),
        revision: joined.revision,
        snapshot: joined.snapshot,
        demods: joined.demods,
        access: grant.access,
    }));
    control(&lanes, &welcome)?;

    // Questions passed to the controller that it has not answered yet.
    // No more are read than its answers have room for, so that none is
    // lost: a client that asks faster than it is answered waits.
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
                        let result = subs.set(sub, &spec, &engine, &lanes.audio, &counters).await?;
                        control(&lanes, &ServerMsg::SubResult { sub, result })?;
                    }
                    ClientMsg::Unsubscribe { sub } => {
                        subs.remove(sub);
                        untold.remove(&sub);
                    }
                    // Each of these is answered once by the controller.
                    msg @ (ClientMsg::Cmd { .. } | ClientMsg::Stats { .. }) => {
                        unanswered += 1;
                        engine.client_msg(client, msg)?;
                    }
                }
            }
            row = rows.recv() => match row {
                Ok(row) => {
                    for (&sub, spectrum) in &mut subs.spectrum {
                        let Some(frame) = spectrum.on_row(sub, &row) else { continue };
                        // Told of what it missed before the row that
                        // follows the hole.
                        if let Some(&missed) = untold.get(&sub)
                            && lanes.spectrum.capacity() > 0
                        {
                            control(&lanes, &gap(sub, missed))?;
                            untold.remove(&sub);
                        }
                        match lanes.spectrum.try_send(frame) {
                            Ok(()) => {}
                            // The client is not taking rows as fast as
                            // they come: this one is skipped.
                            Err(TrySendError::Full(_)) => {
                                counters.add_spectrum_rows(1);
                                *untold.entry(sub).or_default() += 1;
                            }
                            Err(TrySendError::Closed(_)) => return Err(ConnError::Closed),
                        }
                    }
                }
                // Skipped rows only cost this client some waterfall lines;
                // it is told, and they are counted.
                Err(RecvError::Lagged(missed)) => {
                    counters.add_spectrum_rows(missed);
                    for &sub in subs.spectrum.keys() {
                        control(&lanes, &gap(sub, missed))?;
                    }
                }
                Err(RecvError::Closed) => return Err(EngineGone.into()),
            },
        }
    }
}

fn gap(sub: u32, missed: u64) -> ServerMsg {
    ServerMsg::Gap {
        sub,
        missed: missed.min(u32::MAX as u64) as u32,
    }
}
