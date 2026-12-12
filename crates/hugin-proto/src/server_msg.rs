use crate::{StateChange, SubInfo, Telemetry, TimeAnchor};
use hugin_types::{ClientId, PluginEvent};
use serde::{Deserialize, Serialize};

/// Every control message the engine sends after the handshake.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ServerMsg {
    /// Outcome of a command; sent only to the client that issued it.
    CmdResult {
        req: u32,
        result: Result<(), String>,
    },
    /// A state change; sent to every client. `origin` is the client whose
    /// command caused it, if any.
    State {
        rev: u64,
        origin: Option<ClientId>,
        change: StateChange,
    },
    SubResult {
        sub: u32,
        result: Result<SubInfo, String>,
    },
    /// The engine dropped `missed` items of a subscription for this client.
    Gap {
        sub: u32,
        missed: u32,
    },
    Plugin {
        sub: u32,
        event: PluginEvent,
    },
    Telemetry(Telemetry),
    Time(TimeAnchor),
    Pong(u64),
}
