use crate::WorkerStats;
use serde::{Deserialize, Serialize};

/// Counters of the running stream. All start at zero when it starts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StreamStats {
    pub sample_rate: f64,
    /// Samples handed from the receiver to the DSP threads.
    pub delivered_samples: u64,
    /// Samples lost before that, for everyone: dropped by the receiver or
    /// its driver, or because no buffer was free.
    pub lost_samples: u64,
    /// The spectrum thread and one thread per running channel.
    pub workers: Vec<WorkerStats>,
}
