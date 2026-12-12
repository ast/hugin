use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AudioCodec {
    /// 16-bit little-endian PCM; for local connections.
    Pcm16,
    /// Opus, 20 ms frames, at the given bit rate in bit/s.
    Opus { bitrate: u32 },
}
