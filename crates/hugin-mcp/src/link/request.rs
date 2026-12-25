use super::event::Event;
use super::link_report::LinkReport;
use super::media::Media;
use hugin_proto::{Command, EngineState, EngineStats, StreamSpec, SubInfo};
use tokio::sync::{mpsc, oneshot};

/// What a `Link` asks of the task that owns the connection.
pub(super) enum Request {
    Command {
        cmd: Command,
        reply: oneshot::Sender<Result<(), String>>,
    },
    Stats {
        reply: oneshot::Sender<EngineStats>,
    },
    Ping {
        reply: oneshot::Sender<()>,
    },
    /// How the connection is doing, and whose it is.
    Link {
        reply: oneshot::Sender<LinkReport>,
    },
    /// The mirror of the engine's state and its revision.
    State {
        reply: oneshot::Sender<(EngineState, u64)>,
    },
    Subscribe {
        spec: StreamSpec,
        media: mpsc::UnboundedSender<Media>,
        reply: oneshot::Sender<Result<(u32, SubInfo), String>>,
    },
    Unsubscribe {
        sub: u32,
    },
    Watch {
        events: mpsc::UnboundedSender<Event>,
    },
}
