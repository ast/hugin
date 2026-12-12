use crate::Joined;
use hugin_proto::{ClientMsg, Command, ServerMsg};
use hugin_types::ClientId;
use tokio::sync::{mpsc, oneshot};

pub(crate) enum ControllerMsg {
    Join {
        name: String,
        /// For messages addressed to this client only.
        direct: mpsc::UnboundedSender<ServerMsg>,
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
    Shutdown,
}
