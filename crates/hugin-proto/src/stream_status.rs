use serde::{Deserialize, Serialize};
use std::fmt;

/// Whether an open receiver delivers samples.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StreamStatus {
    /// Not asked to stream.
    Stopped,
    /// Asked to stream, and resting because nobody takes what would come
    /// of it. A subscription to the spectrum or to a channel's audio
    /// starts it.
    Standby,
    Streaming,
}

impl StreamStatus {
    /// Whether the receiver has been asked to stream, at work or resting.
    pub fn is_wanted(self) -> bool {
        self != StreamStatus::Stopped
    }

    pub fn is_streaming(self) -> bool {
        self == StreamStatus::Streaming
    }
}

impl fmt::Display for StreamStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            StreamStatus::Stopped => "stopped",
            StreamStatus::Standby => "standby",
            StreamStatus::Streaming => "streaming",
        })
    }
}
