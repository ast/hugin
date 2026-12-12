use crate::{Command, ReceiverReport, StreamSpec};
use serde::{Deserialize, Serialize};

/// Everything a client sends after the handshake.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ClientMsg {
    /// `req` is chosen by the client and echoed in `ServerMsg::CmdResult`.
    Cmd {
        req: u32,
        cmd: Command,
    },
    /// `sub` is chosen by the client and tags the resulting media frames.
    Subscribe {
        sub: u32,
        spec: StreamSpec,
    },
    /// Replaces the spec of an existing subscription (pan, zoom).
    UpdateSub {
        sub: u32,
        spec: StreamSpec,
    },
    Unsubscribe {
        sub: u32,
    },
    Report(ReceiverReport),
    /// Echoed back as `ServerMsg::Pong` with the same value.
    Ping(u64),
}
