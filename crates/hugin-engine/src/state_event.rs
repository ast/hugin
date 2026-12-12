use hugin_proto::StateChange;
use hugin_types::ClientId;

/// A committed state change, broadcast to every connection.
#[derive(Debug, Clone)]
pub struct StateEvent {
    pub rev: u64,
    /// The client whose command caused the change, if any.
    pub origin: Option<ClientId>,
    pub change: StateChange,
}
