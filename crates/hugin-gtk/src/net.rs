//! The connection to the engine, on a thread of its own so that the GTK main
//! loop never waits for the network.

use hugin_client::{
    AudioDecoder, AudioSink, AudioTimeline, ClientError, EngineRef, JitterMeter, NetConfig,
    Reconnect, ServerEvent,
};
use hugin_proto::{
    AudioCodec, ClientMsg, MediaHeader, MediaKind, ServerMsg, SpectrumFrame, Welcome,
};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

/// Subscription id of the main spectrum display.
pub const SPECTRUM_SUB: u32 = 1;

/// Subscription id of the audio of the selected channel.
pub const AUDIO_SUB: u32 = 2;

/// What the network thread tells the user interface.
#[derive(Debug)]
pub enum UiEvent {
    Connected(Box<Welcome>),
    Msg(ServerMsg),
    Spectrum(MediaHeader, SpectrumFrame),
    /// The level of the signal listened to, in dBFS: the strongest of
    /// the last tenth of a second.
    Level(f32),
    /// The engine is not there, and is being tried again; the text says
    /// why. `lost` when it was there before.
    Waiting {
        lost: bool,
        reason: String,
    },
    /// The engine is one not met before, and is not connected to until
    /// the user says it is to be trusted (`NetRequest::Trust`).
    UnknownEngine {
        engine: String,
        fingerprint: String,
    },
    /// There is no connection and trying again will not give one; the
    /// text says why.
    Disconnected(String),
}

/// Events the interface may have waiting before new spectrum rows are
/// dropped. Control messages are queued regardless: the queue has no bound,
/// so that the network thread, which also plays the audio, never waits for
/// the interface.
const UI_BACKLOG: usize = 64;

/// A connection that held this long was one: the next attempt after it
/// is made at once.
const HELD: Duration = Duration::from_secs(5);

/// Audio packets to a level told to the interface: a tenth of a second.
const LEVEL_EVERY: u32 = 5;

/// Where the network thread sends the audio it receives.
pub struct Playback {
    pub sink: AudioSink,
    /// The codec the interface subscribes with.
    pub codec: AudioCodec,
}

/// What the interface asks of the network thread.
#[derive(Debug)]
pub enum NetRequest {
    /// Leave the engine and connect to this one.
    Engine(EngineRef),
    /// The engine that was asked about (`UiEvent::UnknownEngine`) is the
    /// one meant: remember its key and connect to it. The text is the
    /// fingerprint the user was shown; nothing happens unless it is that
    /// of the key the engine being asked about showed.
    Trust(String),
}

/// Connects to the engine, and to it again whenever it is lost. Returns a
/// sender for messages to the engine, one for requests to the network
/// thread itself, and a receiver for what comes back. Audio goes straight from the network
/// thread to `playback`, without a detour through the interface.
pub fn spawn(
    engine: EngineRef,
    playback: Option<Playback>,
) -> (
    mpsc::UnboundedSender<ClientMsg>,
    mpsc::UnboundedSender<NetRequest>,
    async_channel::Receiver<UiEvent>,
) {
    let (to_engine, mut outgoing) = mpsc::unbounded_channel::<ClientMsg>();
    let (to_net, mut requests) = mpsc::unbounded_channel::<NetRequest>();
    let (to_ui, ui_events) = async_channel::unbounded();

    std::thread::Builder::new()
        .name("hugin-net".into())
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("could not start the network runtime");
            let ended = runtime.block_on(async {
                let mut audio = match playback {
                    Some(playback) => Some((AudioDecoder::new(playback.codec)?, playback.sink)),
                    None => None,
                };
                let mut samples = Vec::new();
                // How evenly the packets come: what the cushion before the
                // sound card follows.
                let mut meter = JitterMeter::new();
                let mut cushion_ms = *JitterMeter::CUSHION_MS.start();
                let mut packets = 0u32;
                // The strongest level of the packets since the last was
                // told, and how many they are.
                let mut level: Option<f32> = None;
                let mut level_packets = 0;

                let mut reconnect = Reconnect::new(engine, "hugin-gtk", NetConfig::for_user());
                let mut met = false;
                loop {
                    // What the interface asked of an engine that is not
                    // there is not kept for the one that answers.
                    while outgoing.try_recv().is_ok() {}
                    let attempt = {
                        let connecting = reconnect.connect(|err, _| {
                            let _ = to_ui.try_send(UiEvent::Waiting {
                                lost: met,
                                reason: err.to_string(),
                            });
                        });
                        tokio::pin!(connecting);
                        loop {
                            tokio::select! {
                                attempt = &mut connecting => break Ok(attempt),
                                msg = outgoing.recv() => if msg.is_none() {
                                    return Ok(());
                                },
                                request = requests.recv() => match request {
                                    Some(NetRequest::Engine(engine)) => break Err(engine),
                                    Some(NetRequest::Trust(_)) => {}
                                    None => return Ok(()),
                                },
                            }
                        }
                    };
                    let attempt = match attempt {
                        Ok(attempt) => attempt,
                        // Another engine was asked for meanwhile.
                        Err(engine) => {
                            reconnect.set_engine(engine);
                            met = false;
                            continue;
                        }
                    };
                    // An error here is one that trying again does not mend.
                    // It is said, and the thread waits to be told of
                    // another engine.
                    let (mut client, welcome) = match attempt {
                        Ok(connected) => connected,
                        Err(err) => {
                            // An engine not met before is the user's to
                            // judge; anything else is only said.
                            let mut unknown = match err {
                                ClientError::UnknownEngine(unknown) => {
                                    let _ = to_ui.try_send(UiEvent::UnknownEngine {
                                        engine: unknown.called.clone(),
                                        fingerprint: unknown.key.fingerprint().to_string(),
                                    });
                                    Some(unknown)
                                }
                                err => {
                                    let _ = to_ui.try_send(UiEvent::Disconnected(err.to_string()));
                                    None
                                }
                            };
                            loop {
                                match requests.recv().await {
                                    Some(NetRequest::Engine(engine)) => {
                                        reconnect.set_engine(engine);
                                        met = false;
                                        break;
                                    }
                                    Some(NetRequest::Trust(fingerprint)) => {
                                        // An answer about another key
                                        // than this engine's is none.
                                        let Some(unknown) = unknown.take_if(|unknown| unknown.shows(&fingerprint)) else {
                                            continue;
                                        };
                                        match unknown.trust() {
                                            // The same engine again, now known.
                                            Ok(()) => break,
                                            Err(err) => {
                                                let _ = to_ui.try_send(UiEvent::Disconnected(err.to_string()));
                                            }
                                        }
                                    }
                                    None => return Ok(()),
                                }
                            }
                            continue;
                        }
                    };
                    met = true;
                    if let Some((decoder, _)) = audio.as_mut() {
                        decoder.reset();
                    }
                    // Begun anew with every connection.
                    let mut timeline = AudioTimeline::new();
                    let _ = to_ui.try_send(UiEvent::Connected(Box::new(welcome)));
                    let since = Instant::now();

                    // `Ok(None)` when the interface is gone, `Ok(Some)`
                    // when another engine is asked for, else why this
                    // one was lost.
                    let ended: Result<Option<EngineRef>, String> = async {
                        loop {
                            tokio::select! {
                                request = requests.recv() => match request {
                                    Some(NetRequest::Engine(engine)) => return Ok(Some(engine)),
                                    Some(NetRequest::Trust(_)) => {}
                                    None => return Ok(None),
                                },
                                msg = outgoing.recv() => match msg {
                                    Some(msg) => client.send(&msg).await.map_err(|err| err.to_string())?,
                                    // The interface is gone.
                                    None => return Ok(None),
                                },
                                event = client.recv() => match event.map_err(|err| err.to_string())? {
                                    None => return Err("it closed the connection".to_string()),
                                    Some(ServerEvent::Msg(msg)) => {
                                        // A new audio stream owes nothing to
                                        // the one before it.
                                        if let ServerMsg::SubResult { sub: AUDIO_SUB, .. } = &msg
                                            && let Some((decoder, _)) = audio.as_mut()
                                        {
                                            decoder.reset();
                                        }
                                        // Control messages are never dropped, and
                                        // never waited for: an error means the
                                        // interface is gone.
                                        if to_ui.try_send(UiEvent::Msg(msg)).is_err() {
                                            return Ok(None);
                                        }
                                    }
                                    Some(ServerEvent::Media(header, payload)) => match header.kind {
                                        MediaKind::Spectrum => {
                                            // A busy interface skips frames
                                            // rather than fall behind.
                                            if to_ui.len() < UI_BACKLOG
                                                && let Ok(frame) = SpectrumFrame::decode(payload)
                                            {
                                                let _ = to_ui.try_send(UiEvent::Spectrum(header, frame));
                                            }
                                        }
                                        MediaKind::Audio => {
                                            if header.sub == AUDIO_SUB {
                                                if let Some(dbfs) = header.level_dbfs() {
                                                    level = Some(level.map_or(dbfs, |level| level.max(dbfs)));
                                                }
                                                level_packets += 1;
                                                if level_packets >= LEVEL_EVERY {
                                                    level_packets = 0;
                                                    if let Some(dbfs) = level.take()
                                                        && to_ui.len() < UI_BACKLOG
                                                    {
                                                        let _ = to_ui.try_send(UiEvent::Level(dbfs));
                                                    }
                                                }
                                            }
                                            if header.sub == AUDIO_SUB
                                                && let Some((decoder, sink)) = audio.as_mut()
                                            {
                                                let hole = header.flags & MediaHeader::FLAG_DISCONTINUITY != 0;
                                                meter.packet(header.t, Instant::now());
                                                samples.clear();
                                                timeline.push(header.t, hole, &payload, decoder, &mut samples);
                                                sink.push(&samples);
                                                // Once a second: more in hand when packets
                                                // come unevenly, less when they do not.
                                                packets += 1;
                                                if packets.is_multiple_of(50) && meter.cushion_ms().abs_diff(cushion_ms) >= 10 {
                                                    cushion_ms = meter.cushion_ms();
                                                    sink.set_cushion_ms(cushion_ms);
                                                }
                                            }
                                        }
                                    },
                                },
                            }
                        }
                    }
                    .await;
                    let reason = match ended {
                        Ok(None) => return Ok(()),
                        Ok(Some(engine)) => {
                            reconnect.set_engine(engine);
                            met = false;
                            continue;
                        }
                        Err(reason) => reason,
                    };
                    let _ = to_ui.try_send(UiEvent::Waiting { lost: true, reason });
                    if since.elapsed() < HELD {
                        tokio::time::sleep(reconnect.next_delay()).await;
                    }
                }
            });
            if let Err(reason) = ended {
                let _ = to_ui.try_send(UiEvent::Disconnected(reason));
            }
        })
        .expect("could not start the network thread");

    (to_engine, to_net, ui_events)
}
