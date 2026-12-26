use super::peak_level::PeakLevel;
use super::{AUDIO_SUB, NetRequest, Playback, UiEvent};
use hugin_client::{Client, ClientError, EngineRef, NetConfig, Player, Reconnect, ServerEvent};
use hugin_proto::{ClientMsg, MediaHeader, MediaKind, ServerMsg, SpectrumFrame, Welcome};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

/// Events the interface may have waiting before new spectrum rows are
/// dropped. Control messages are queued regardless: the queue has no bound,
/// so that the network thread, which also plays the audio, never waits for
/// the interface.
const UI_BACKLOG: usize = 64;

/// A connection that held this long was one: the next attempt after it
/// is made at once.
const HELD: Duration = Duration::from_secs(5);

/// What the network thread does when a step is over.
enum Next {
    /// Tries the engine again.
    Again,
    /// Leaves it for this one.
    Engine(EngineRef),
    /// Ends: the interface is gone.
    Quit,
}

/// The network thread's work: keeps a connection to the engine the
/// interface asks for, and passes what goes between them.
pub(super) struct Worker {
    outgoing: mpsc::UnboundedReceiver<ClientMsg>,
    requests: mpsc::UnboundedReceiver<NetRequest>,
    to_ui: async_channel::Sender<UiEvent>,
    /// Plays the audio, straight from this thread.
    player: Option<Player>,
    level: PeakLevel,
}

impl Worker {
    pub fn new(
        outgoing: mpsc::UnboundedReceiver<ClientMsg>,
        requests: mpsc::UnboundedReceiver<NetRequest>,
        to_ui: async_channel::Sender<UiEvent>,
    ) -> Worker {
        Worker {
            outgoing,
            requests,
            to_ui,
            player: None,
            level: PeakLevel::default(),
        }
    }

    /// Runs until the interface is gone. An error is one that leaves
    /// nothing to run with.
    pub async fn run(
        mut self,
        engine: EngineRef,
        playback: Option<Playback>,
    ) -> Result<(), String> {
        if let Some(playback) = playback {
            self.player = Some(Player::new(playback.codec, playback.sink)?);
        }
        let mut reconnect = Reconnect::new(engine, "hugin-gtk", NetConfig::for_user());
        // Whether this engine has been connected to.
        let mut met = false;
        loop {
            // What the interface asked of an engine that is not there is
            // not kept for the one that answers.
            while self.outgoing.try_recv().is_ok() {}
            let next = match self.connect(&mut reconnect, met).await {
                Ok(Ok((client, welcome))) => {
                    met = true;
                    self.serve(client, welcome, &mut reconnect).await
                }
                Ok(Err(err)) => self.refused(err).await,
                Err(next) => next,
            };
            match next {
                Next::Again => {}
                Next::Engine(engine) => {
                    reconnect.set_engine(engine);
                    met = false;
                }
                Next::Quit => return Ok(()),
            }
        }
    }

    fn tell(&self, event: UiEvent) {
        let _ = self.to_ui.try_send(event);
    }

    /// Tries until the engine answers or trying cannot help, telling the
    /// interface why each try failed. `Err` if something else is to be
    /// done instead.
    async fn connect(
        &mut self,
        reconnect: &mut Reconnect,
        met: bool,
    ) -> Result<Result<(Client, Welcome), ClientError>, Next> {
        let to_ui = self.to_ui.clone();
        let connecting = reconnect.connect(|err, _| {
            let _ = to_ui.try_send(UiEvent::Waiting {
                lost: met,
                reason: err.to_string(),
            });
        });
        tokio::pin!(connecting);
        loop {
            tokio::select! {
                attempt = &mut connecting => return Ok(attempt),
                msg = self.outgoing.recv() => if msg.is_none() {
                    return Err(Next::Quit);
                },
                request = self.requests.recv() => match request {
                    Some(NetRequest::Engine(engine)) => return Err(Next::Engine(engine)),
                    Some(NetRequest::Trust(_)) => {}
                    None => return Err(Next::Quit),
                },
            }
        }
    }

    /// The engine cannot be connected to, and trying again does not mend
    /// it. That is said, and the interface waited for: to name another
    /// engine, or to say that one not met before is to be trusted.
    async fn refused(&mut self, err: ClientError) -> Next {
        let mut unknown = match err {
            ClientError::UnknownEngine(unknown) => {
                self.tell(UiEvent::UnknownEngine {
                    engine: unknown.called.clone(),
                    fingerprint: unknown.key.fingerprint().to_string(),
                });
                Some(unknown)
            }
            err => {
                self.tell(UiEvent::Disconnected(err.to_string()));
                None
            }
        };
        loop {
            match self.requests.recv().await {
                Some(NetRequest::Engine(engine)) => return Next::Engine(engine),
                Some(NetRequest::Trust(fingerprint)) => {
                    // An answer about another key than this engine's is
                    // none.
                    let Some(unknown) = unknown.take_if(|unknown| unknown.shows(&fingerprint))
                    else {
                        continue;
                    };
                    match unknown.trust() {
                        // The same engine again, now known.
                        Ok(()) => return Next::Again,
                        Err(err) => self.tell(UiEvent::Disconnected(err.to_string())),
                    }
                }
                None => return Next::Quit,
            }
        }
    }

    /// Passes messages both ways for as long as the connection holds.
    async fn serve(
        &mut self,
        mut client: Client,
        welcome: Welcome,
        reconnect: &mut Reconnect,
    ) -> Next {
        if let Some(player) = &mut self.player {
            player.restart();
        }
        self.tell(UiEvent::Connected(Box::new(welcome)));
        let since = Instant::now();
        let reason = match self.exchange(&mut client).await {
            Ok(next) => return next,
            Err(reason) => reason,
        };
        self.tell(UiEvent::Waiting { lost: true, reason });
        if since.elapsed() < HELD {
            tokio::time::sleep(reconnect.next_delay()).await;
        }
        Next::Again
    }

    /// `Err` says why the engine was lost.
    async fn exchange(&mut self, client: &mut Client) -> Result<Next, String> {
        loop {
            tokio::select! {
                request = self.requests.recv() => match request {
                    Some(NetRequest::Engine(engine)) => return Ok(Next::Engine(engine)),
                    Some(NetRequest::Trust(_)) => {}
                    None => return Ok(Next::Quit),
                },
                msg = self.outgoing.recv() => match msg {
                    Some(msg) => client.send(&msg).await.map_err(|err| err.to_string())?,
                    None => return Ok(Next::Quit),
                },
                event = client.recv() => match event.map_err(|err| err.to_string())? {
                    None => return Err("it closed the connection".to_string()),
                    Some(ServerEvent::Msg(msg)) => {
                        // A new audio stream owes nothing to the one
                        // before it.
                        if let ServerMsg::SubResult { sub: AUDIO_SUB, .. } = &msg
                            && let Some(player) = &mut self.player
                        {
                            player.restart();
                        }
                        // Control messages are never dropped, and never
                        // waited for: an error means the interface is
                        // gone.
                        if self.to_ui.try_send(UiEvent::Msg(msg)).is_err() {
                            return Ok(Next::Quit);
                        }
                    }
                    Some(ServerEvent::Media(header, payload)) => match header.kind {
                        MediaKind::Spectrum => {
                            if self.ui_has_room()
                                && let Ok(frame) = SpectrumFrame::decode(payload)
                            {
                                self.tell(UiEvent::Spectrum(header, frame));
                            }
                        }
                        MediaKind::Audio => self.audio(&header, &payload),
                    },
                },
            }
        }
    }

    /// A busy interface skips rows and levels rather than fall behind.
    fn ui_has_room(&self) -> bool {
        self.to_ui.len() < UI_BACKLOG
    }

    fn audio(&mut self, header: &MediaHeader, payload: &[u8]) {
        if header.sub != AUDIO_SUB {
            return;
        }
        if let Some(dbfs) = self.level.packet(header.level_dbfs())
            && self.ui_has_room()
        {
            self.tell(UiEvent::Level(dbfs));
        }
        if let Some(player) = &mut self.player {
            player.packet(header, payload);
        }
    }
}
