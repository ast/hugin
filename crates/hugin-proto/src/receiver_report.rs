use hugin_types::StreamTime;
use serde::{Deserialize, Serialize};

/// Sent by the client a few times per second so the engine can see end-to-end
/// lag even when a tunnel hides congestion from the socket.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReceiverReport {
    /// Stream time of the newest media frame the client has received.
    pub newest_media: StreamTime,
    /// Latest round-trip time measured with `Ping`/`Pong`, in microseconds.
    pub rtt_us: u32,
}
