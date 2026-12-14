use crate::{EngineStats, Signal, StateChange, SubInfo, TimeAnchor};
use hugin_types::{ClientId, PluginEvent, StreamTime};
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
    /// The engine skipped `missed` items of a subscription for this client,
    /// which was not taking them fast enough.
    Gap {
        sub: u32,
        missed: u32,
    },
    Plugin {
        sub: u32,
        event: PluginEvent,
    },
    /// What a signals subscription found in the spectrum from stream time
    /// `t` on, by frequency. Each report stands alone: a signal no longer
    /// in it is no longer there.
    Signals {
        sub: u32,
        t: StreamTime,
        signals: Vec<Signal>,
    },
    /// The answer to `ClientMsg::Stats`.
    Stats {
        req: u32,
        stats: Box<EngineStats>,
    },
    Time(TimeAnchor),
    Pong(u64),
}
