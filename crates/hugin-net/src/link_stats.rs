use std::time::Duration;

/// How the link to the other end is doing, as QUIC measures it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkStats {
    /// The round-trip time, smoothed.
    pub rtt: Duration,
    pub sent_packets: u64,
    pub lost_packets: u64,
    /// Bytes that may be on their way at once, as congestion control
    /// has it now.
    pub congestion_window: u64,
}
