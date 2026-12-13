use crate::{ClientCounters, SpectrumRow, StateEvent};
use hugin_proto::{DemodDesc, EngineState};
use hugin_types::ClientId;
use std::sync::Arc;
use tokio::sync::broadcast;

/// What a new connection gets from the controller. The snapshot and the event
/// receiver are created at the same instant, so no change falls between them.
#[derive(Debug)]
pub struct Joined {
    pub client_id: ClientId,
    pub revision: u64,
    pub snapshot: EngineState,
    pub demods: Vec<DemodDesc>,
    pub events: broadcast::Receiver<StateEvent>,
    /// Full-resolution spectrum rows, whenever a receiver is streaming.
    pub rows: broadcast::Receiver<Arc<SpectrumRow>>,
    /// Where the connection counts what its client misses.
    pub counters: Arc<ClientCounters>,
}
