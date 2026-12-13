use crate::{ClientStats, StreamStats};
use serde::{Deserialize, Serialize};

/// The engine's health in numbers, for measuring and debugging. Asked for
/// with `ClientMsg::Stats`; two answers some time apart give rates.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EngineStats {
    /// Time since the engine started, in microseconds.
    pub uptime_us: u64,
    pub clients: Vec<ClientStats>,
    /// `None` while no receiver is streaming.
    pub stream: Option<StreamStats>,
}
