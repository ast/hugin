use crate::{AudioPacket, Joined, SpectrumRow};
use hugin_proto::{Access, Command, ServerMsg};
use hugin_types::{ChannelId, ClientId};
use std::sync::Arc;
use tokio::sync::{broadcast, mpsc, oneshot};

pub(crate) enum ControllerMsg {
    Join {
        name: String,
        /// What the client may do.
        access: Access,
        /// For messages addressed to this client only.
        direct: mpsc::Sender<ServerMsg>,
        reply: oneshot::Sender<Joined>,
    },
    /// A client's command, answered with a `CmdResult` of the same `req`.
    Cmd {
        client: ClientId,
        req: u32,
        cmd: Command,
    },
    /// A client asks for the statistics, answered with `Stats`.
    Stats {
        client: ClientId,
        req: u32,
    },
    Leave {
        client: ClientId,
    },
    /// A command from the process hosting the engine rather than a client.
    Local {
        cmd: Command,
        reply: oneshot::Sender<Result<(), String>>,
    },
    /// Asks for a channel's audio; `None` if there is no such channel.
    Audio {
        channel: ChannelId,
        reply: oneshot::Sender<Option<broadcast::Receiver<Arc<AudioPacket>>>>,
    },
    /// Asks for the spectrum's rows, at full resolution.
    Rows {
        reply: oneshot::Sender<broadcast::Receiver<Arc<SpectrumRow>>>,
    },
    Shutdown,
}
