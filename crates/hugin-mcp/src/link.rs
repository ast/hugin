//! One connection to an engine, shared by every tool call that uses it.
//!
//! A task owns the connection. It keeps a mirror of the engine's state,
//! hands each answer to whoever asked, and each media frame to its
//! subscription. Nothing the engine sends is skipped or lost while a caller
//! waits for something else.

mod event;
mod link_report;
mod media;
mod request;
mod subscription;

pub use event::Event;
pub use link_report::LinkReport;
pub use media::Media;
pub use subscription::Subscription;

use hugin_client::{Client, NetConfig, ServerEvent};
use hugin_proto::{
    ClientMsg, Command, Endpoint, EngineState, EngineStats, ServerMsg, StreamSpec, SubInfo, Welcome,
};
use request::Request;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, oneshot};

/// How long an answer from the engine is waited for.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(10);

const GONE: &str = "the connection to the engine was lost";

#[derive(Clone)]
pub struct Link {
    requests: mpsc::UnboundedSender<Request>,
    welcome: Arc<Welcome>,
}

/// The task's side: the connection and everyone waiting on it.
struct Actor {
    client: Client,
    state: EngineState,
    revision: u64,
    next_id: u32,
    commands: HashMap<u32, oneshot::Sender<Result<(), String>>>,
    stats: HashMap<u32, oneshot::Sender<EngineStats>>,
    pings: HashMap<u64, oneshot::Sender<()>>,
    /// Subscriptions asked for and not yet answered.
    subscribing: HashMap<u32, Subscribing>,
    subscriptions: HashMap<u32, mpsc::UnboundedSender<Media>>,
    watchers: Vec<mpsc::UnboundedSender<Event>>,
}

struct Subscribing {
    media: mpsc::UnboundedSender<Media>,
    reply: oneshot::Sender<Result<(u32, SubInfo), String>>,
}

impl Link {
    /// Connects to the engine at `endpoint` under the name `hugin-mcp`,
    /// with the key and the memory of engines that `net` names. One
    /// that was found by the name it announces (`announced`) is known by
    /// that name, wherever it is.
    pub async fn connect(
        endpoint: &Endpoint,
        announced: Option<&str>,
        net: &NetConfig,
    ) -> Result<Link, String> {
        let connected = match announced {
            Some(engine) => Client::connect_named(endpoint, engine, "hugin-mcp", net).await,
            None => Client::connect_with(endpoint, "hugin-mcp", net).await,
        };
        let (client, welcome) = connected.map_err(|err| err.to_string())?;
        let (requests, inbox) = mpsc::unbounded_channel();
        let actor = Actor {
            client,
            state: welcome.snapshot.clone(),
            revision: welcome.revision,
            next_id: 1,
            commands: HashMap::new(),
            stats: HashMap::new(),
            pings: HashMap::new(),
            subscribing: HashMap::new(),
            subscriptions: HashMap::new(),
            watchers: Vec::new(),
        };
        tokio::spawn(actor.run(inbox));
        Ok(Link {
            requests,
            welcome: Arc::new(welcome),
        })
    }

    /// Whether the connection has ended.
    pub fn is_closed(&self) -> bool {
        self.requests.is_closed()
    }

    /// What the engine said of itself when the connection was made.
    pub fn welcome(&self) -> &Welcome {
        &self.welcome
    }

    async fn ask<T>(
        &self,
        request: impl FnOnce(oneshot::Sender<T>) -> Request,
    ) -> Result<T, String> {
        let (reply, answer) = oneshot::channel();
        self.requests
            .send(request(reply))
            .map_err(|_| GONE.to_string())?;
        match tokio::time::timeout(ANSWER_TIMEOUT, answer).await {
            Ok(Ok(answer)) => Ok(answer),
            Ok(Err(_)) => Err(GONE.to_string()),
            Err(_) => Err("the engine did not answer in time".to_string()),
        }
    }

    /// Sends a command and waits for the engine's verdict. When this
    /// returns, the state mirror shows what the command changed.
    pub async fn command(&self, cmd: Command) -> Result<(), String> {
        let result = self.ask(|reply| Request::Command { cmd, reply }).await?;
        // The verdict can overtake the changes it caused; a ping cannot.
        self.ping().await?;
        result
    }

    /// How the connection is doing, as its transport measures it.
    pub async fn link_report(&self) -> Result<LinkReport, String> {
        self.ask(|reply| Request::Link { reply }).await
    }

    /// The time for a message to reach the engine's connection task and its
    /// echo to come back.
    pub async fn ping(&self) -> Result<Duration, String> {
        let started = Instant::now();
        self.ask(|reply| Request::Ping { reply }).await?;
        Ok(started.elapsed())
    }

    /// The engine's statistics, and how long its controller took to answer.
    pub async fn stats(&self) -> Result<(EngineStats, Duration), String> {
        let started = Instant::now();
        let stats = self.ask(|reply| Request::Stats { reply }).await?;
        Ok((stats, started.elapsed()))
    }

    /// The engine's state as last heard of, and its revision.
    pub async fn state(&self) -> Result<(EngineState, u64), String> {
        self.ask(|reply| Request::State { reply }).await
    }

    pub async fn subscribe(&self, spec: StreamSpec) -> Result<Subscription, String> {
        let (media_tx, media) = mpsc::unbounded_channel();
        let (sub, info) = self
            .ask(|reply| Request::Subscribe {
                spec,
                media: media_tx,
                reply,
            })
            .await??;
        Ok(Subscription {
            sub,
            info,
            media,
            requests: self.requests.clone(),
        })
    }

    /// Everything the engine reports unasked from now on, until the
    /// receiver is dropped.
    pub fn watch(&self) -> Result<mpsc::UnboundedReceiver<Event>, String> {
        let (events, receiver) = mpsc::unbounded_channel();
        self.requests
            .send(Request::Watch { events })
            .map_err(|_| GONE.to_string())?;
        Ok(receiver)
    }
}

impl Actor {
    async fn run(mut self, mut inbox: mpsc::UnboundedReceiver<Request>) {
        loop {
            tokio::select! {
                request = inbox.recv() => {
                    // Every `Link` is gone: nobody needs the connection.
                    let Some(request) = request else { return };
                    if self.on_request(request).await.is_err() {
                        return;
                    }
                }
                event = self.client.recv() => match event {
                    Ok(Some(event)) => self.on_event(event),
                    // Closed or broken: those waiting learn of it when their
                    // reply channels are dropped with this task.
                    Ok(None) | Err(_) => return,
                },
            }
        }
    }

    fn id(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1).max(1);
        id
    }

    async fn on_request(&mut self, request: Request) -> Result<(), ()> {
        let msg = match request {
            Request::Command { cmd, reply } => {
                let req = self.id();
                self.commands.insert(req, reply);
                ClientMsg::Cmd { req, cmd }
            }
            Request::Stats { reply } => {
                let req = self.id();
                self.stats.insert(req, reply);
                ClientMsg::Stats { req }
            }
            Request::Ping { reply } => {
                let value = self.id() as u64;
                self.pings.insert(value, reply);
                ClientMsg::Ping(value)
            }
            Request::Link { reply } => {
                let _ = reply.send(LinkReport {
                    stats: self.client.link_stats(),
                    engine_key: self
                        .client
                        .engine_key()
                        .map(|key| key.fingerprint().to_string()),
                });
                return Ok(());
            }
            Request::State { reply } => {
                let _ = reply.send((self.state.clone(), self.revision));
                return Ok(());
            }
            Request::Subscribe { spec, media, reply } => {
                let sub = self.id();
                self.subscribing.insert(sub, Subscribing { media, reply });
                ClientMsg::Subscribe { sub, spec }
            }
            Request::Unsubscribe { sub } => {
                self.subscriptions.remove(&sub);
                ClientMsg::Unsubscribe { sub }
            }
            Request::Watch { events } => {
                self.watchers.push(events);
                return Ok(());
            }
        };
        self.client.send(&msg).await.map_err(|_| ())
    }

    fn on_event(&mut self, event: ServerEvent) {
        let received = Instant::now();
        let msg = match event {
            ServerEvent::Media(header, payload) => {
                if let Some(media) = self.subscriptions.get(&header.sub) {
                    let _ = media.send(Media {
                        header,
                        payload,
                        received,
                    });
                }
                return;
            }
            ServerEvent::Msg(msg) => msg,
        };
        match msg {
            ServerMsg::CmdResult { req, result } => {
                if let Some(reply) = self.commands.remove(&req) {
                    let _ = reply.send(result);
                }
            }
            ServerMsg::Stats { req, stats } => {
                if let Some(reply) = self.stats.remove(&req) {
                    let _ = reply.send(*stats);
                }
            }
            ServerMsg::Pong(value) => {
                if let Some(reply) = self.pings.remove(&value) {
                    let _ = reply.send(());
                }
            }
            ServerMsg::SubResult { sub, result } => {
                if let Some(waiting) = self.subscribing.remove(&sub) {
                    if result.is_ok() {
                        self.subscriptions.insert(sub, waiting.media);
                    }
                    let _ = waiting.reply.send(result.map(|info| (sub, info)));
                }
            }
            msg @ (ServerMsg::State { .. } | ServerMsg::Gap { .. }) => {
                if let ServerMsg::State { rev, change, .. } = &msg {
                    self.revision = *rev;
                    change.clone().apply(&mut self.state);
                }
                self.watchers.retain(|events| {
                    events
                        .send(Event {
                            msg: msg.clone(),
                            received,
                        })
                        .is_ok()
                });
            }
            ServerMsg::Plugin { .. } => {}
        }
    }
}
