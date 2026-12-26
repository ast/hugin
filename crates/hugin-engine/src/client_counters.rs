use std::sync::atomic::{AtomicU64, Ordering};

/// What a client has missed by not keeping up, counted by its connection
/// and read by the controller.
#[derive(Debug, Default)]
pub struct ClientCounters {
    /// Rows of the engine's spectrum that a subscription was not sent,
    /// summed over the client's subscriptions: what its `Gap`s add up to.
    spectrum_rows_missed: AtomicU64,
    audio_packets_missed: AtomicU64,
}

impl ClientCounters {
    pub fn spectrum_rows_missed(&self) -> u64 {
        self.spectrum_rows_missed.load(Ordering::Relaxed)
    }

    pub fn audio_packets_missed(&self) -> u64 {
        self.audio_packets_missed.load(Ordering::Relaxed)
    }

    pub(crate) fn add_spectrum_rows(&self, missed: u64) {
        self.spectrum_rows_missed
            .fetch_add(missed, Ordering::Relaxed);
    }

    pub(crate) fn add_audio_packets(&self, missed: u64) {
        self.audio_packets_missed
            .fetch_add(missed, Ordering::Relaxed);
    }
}
