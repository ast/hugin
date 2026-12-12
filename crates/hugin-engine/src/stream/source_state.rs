use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

/// Tuning and counters shared between the controller, which changes them,
/// and the sink on the device thread, which stamps frames with them.
#[derive(Debug)]
pub struct SourceState {
    center_bits: AtomicU64,
    rate_bits: AtomicU64,
    epoch: AtomicU32,
    lost: AtomicU64,
    delivered: AtomicU64,
}

impl SourceState {
    pub fn new(center_hz: f64, sample_rate: f64) -> Self {
        SourceState {
            center_bits: AtomicU64::new(center_hz.to_bits()),
            rate_bits: AtomicU64::new(sample_rate.to_bits()),
            epoch: AtomicU32::new(0),
            lost: AtomicU64::new(0),
            delivered: AtomicU64::new(0),
        }
    }

    pub fn center_hz(&self) -> f64 {
        f64::from_bits(self.center_bits.load(Ordering::Relaxed))
    }

    pub fn sample_rate(&self) -> f64 {
        f64::from_bits(self.rate_bits.load(Ordering::Relaxed))
    }

    pub fn epoch(&self) -> u32 {
        self.epoch.load(Ordering::Relaxed)
    }

    /// Records a retune. Frames from here on carry the new centre frequency
    /// and a new epoch.
    pub fn retune(&self, center_hz: f64) {
        self.center_bits
            .store(center_hz.to_bits(), Ordering::Relaxed);
        self.epoch.fetch_add(1, Ordering::Relaxed);
    }

    /// Samples dropped between the device and the fan-out, for everyone.
    pub fn lost_samples(&self) -> u64 {
        self.lost.load(Ordering::Relaxed)
    }

    /// Samples handed to the fan-out.
    pub fn delivered_samples(&self) -> u64 {
        self.delivered.load(Ordering::Relaxed)
    }

    pub(crate) fn add_lost(&self, samples: u64) {
        self.lost.fetch_add(samples, Ordering::Relaxed);
    }

    pub(crate) fn add_delivered(&self, samples: u64) {
        self.delivered.fetch_add(samples, Ordering::Relaxed);
    }
}
