use serde::{Deserialize, Serialize};

/// What one of the engine's DSP threads has done since the stream started.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkerStats {
    /// `"spectrum"`, or `"channel N"` with the channel's id.
    pub name: String,
    /// Samples the thread missed because its queue was full: it could not
    /// keep up.
    pub dropped_samples: u64,
    /// Time spent processing, as opposed to waiting for samples, in
    /// nanoseconds of wall clock.
    pub busy_ns: u64,
    /// Processor time the thread has used since it started, in nanoseconds.
    pub cpu_ns: u64,
}
