use crate::audio_sub::AudioSub;
use crate::signals_sub::SignalsSub;
use crate::spectrum_sub::SpectrumSub;
use crate::{ClientCounters, ConnError, EngineGone, EngineHandle};
use futures_util::{SinkExt, StreamExt};
use hugin_proto::{
    ClientMsg, Frame, FrameCodec, Hello, ServerHello, ServerMsg, StreamSpec, SubInfo, TimeAnchor,
    Welcome, exchange_preamble,
};
use hugin_types::{ClientId, StreamTime};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::mpsc;
use tokio::time::timeout;
use tokio_util::codec::Framed;

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);

/// Subscriptions one client may hold.
const MAX_SUBSCRIPTIONS: usize = 32;

/// Audio frames (20 ms each) that may wait for the socket before new ones
/// are dropped.
const AUDIO_QUEUE: usize = 10;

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
    signals: HashMap<u32, SignalsSub>,
}

impl Subscriptions {
    fn remove(&mut self, sub: u32) {
        self.spectrum.remove(&sub);
        self.audio.remove(&sub);
        self.signals.remove(&sub);
    }

    fn len(&self) -> usize {
        self.spectrum.len() + self.audio.len() + self.signals.len()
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
        let known = self.spectrum.contains_key(&sub)
            || self.audio.contains_key(&sub)
            || self.signals.contains_key(&sub);
        if !known && self.len() >= MAX_SUBSCRIPTIONS {
            return Ok(Err(format!("at most {MAX_SUBSCRIPTIONS} subscriptions")));
        }
        Ok(match spec {
            StreamSpec::Spectrum { .. } => SpectrumSub::new(spec).map(|(new, info)| {
                self.remove(sub);
                self.spectrum.insert(sub, new);
                info
            }),
            StreamSpec::Signals { .. } => SignalsSub::new(spec).map(|(new, info)| {
                self.remove(sub);
                self.signals.insert(sub, new);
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
    let counters = joined.counters;
    let mut subs = Subscriptions::default();
    let (media_tx, mut media_rx) = mpsc::channel::<Frame>(AUDIO_QUEUE);

    let welcome = ServerHello::Welcome(Box::new(Welcome {
        client_id: client,
        engine_version: env!("CARGO_PKG_VERSION").to_string(),
        revision: joined.revision,
        snapshot: joined.snapshot,
        demods: joined.demods,
        time: TimeAnchor::now(StreamTime::ZERO),
    }));
    framed.send(Frame::control(&welcome)?).await?;

    loop {
        tokio::select! {
            // In order of urgency: a client short of bandwidth gets state
            // and audio before spectrum.
            biased;

            Some(msg) = direct_rx.recv() => {
                framed.send(Frame::control(&msg)?).await?;
            }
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
            Some(frame) = media_rx.recv() => {
                framed.send(frame).await?;
            }
            frame = framed.next() => {
                let Some(frame) = frame else { return Ok(()) };
                match frame?.decode_control::<ClientMsg>()? {
                    ClientMsg::Ping(value) => {
                        framed.send(Frame::control(&ServerMsg::Pong(value))?).await?;
                    }
                    ClientMsg::Subscribe { sub, spec } | ClientMsg::UpdateSub { sub, spec } => {
                        let result = subs.set(sub, &spec, &engine, &media_tx, &counters).await?;
                        framed.send(Frame::control(&ServerMsg::SubResult { sub, result })?).await?;
                    }
                    ClientMsg::Unsubscribe { sub } => subs.remove(sub),
                    msg => engine.client_msg(client, msg)?,
                }
            }
            row = rows.recv() => match row {
                Ok(row) => {
                    for (&sub, spectrum) in &mut subs.spectrum {
                        if let Some(frame) = spectrum.on_row(sub, &row) {
                            framed.send(frame).await?;
                        }
                    }
                    for (&sub, signals) in &mut subs.signals {
                        if let Some(report) = signals.on_row(sub, &row) {
                            framed.send(Frame::control(&report)?).await?;
                        }
                    }
                }
                // Skipped rows only cost this client some waterfall lines;
                // it is told, and they are counted.
                Err(RecvError::Lagged(missed)) => {
                    counters.add_spectrum_rows(missed);
                    for &sub in subs.spectrum.keys() {
                        let gap = ServerMsg::Gap {
                            sub,
                            missed: missed.min(u32::MAX as u64) as u32,
                        };
                        framed.send(Frame::control(&gap)?).await?;
                    }
                }
                Err(RecvError::Closed) => return Err(EngineGone.into()),
            },
        }
    }
}
