use hugin_types::StreamTime;
use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

/// Relates stream time to UTC. For replayed recordings the UTC side is the
/// time of the original capture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeAnchor {
    pub stream: StreamTime,
    /// Microseconds since the Unix epoch.
    pub utc_us: u64,
}

impl TimeAnchor {
    /// Anchors the given stream time to the current wall clock.
    pub fn now(stream: StreamTime) -> TimeAnchor {
        let utc_us = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_micros() as u64)
            .unwrap_or(0);
        TimeAnchor { stream, utc_us }
    }
}
