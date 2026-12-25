use crate::{Access, DemodDesc, EngineState};
use hugin_types::ClientId;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Welcome {
    pub client_id: ClientId,
    pub engine_version: String,
    /// Revision of `snapshot`. Every later `ServerMsg::State` has a higher one.
    pub revision: u64,
    pub snapshot: EngineState,
    /// The demodulators a channel can use.
    pub demods: Vec<DemodDesc>,
    /// What this client may do here.
    pub access: Access,
}
