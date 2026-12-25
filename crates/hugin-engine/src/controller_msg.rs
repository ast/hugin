use crate::{AudioPacket, Joined};
use hugin_proto::{Access, ClientMsg, Command, ServerMsg};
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
    Client {
        client: ClientId,
        msg: ClientMsg,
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
    Shutdown,
}
