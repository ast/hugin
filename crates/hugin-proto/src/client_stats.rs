use hugin_types::ClientId;
use serde::{Deserialize, Serialize};

/// A connected client, and what it has missed by not keeping up.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientStats {
    pub id: ClientId,
    pub name: String,
    /// Spectrum rows skipped for this client.
    pub spectrum_rows_missed: u64,
    /// Audio packets (20 ms each) dropped for this client.
    pub audio_packets_missed: u64,
}
