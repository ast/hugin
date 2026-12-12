use serde::{Deserialize, Serialize};
use std::ops::{Add, Sub};

/// Time on the sample clock, in microseconds since the start of the stream.
///
/// Derived from the sample index (`seq / sample_rate`), never from the wall
/// clock at processing time. A `TimeAnchor` relates it to UTC.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize,
)]
pub struct StreamTime(pub u64);

impl StreamTime {
    pub const ZERO: StreamTime = StreamTime(0);

    pub fn from_samples(sample_index: u64, sample_rate: f64) -> Self {
        StreamTime((sample_index as f64 * 1e6 / sample_rate) as u64)
    }

    pub fn as_micros(self) -> u64 {
        self.0
    }

    pub fn as_secs_f64(self) -> f64 {
        self.0 as f64 * 1e-6
    }
}

impl Add<u64> for StreamTime {
    type Output = StreamTime;

    fn add(self, micros: u64) -> StreamTime {
        StreamTime(self.0 + micros)
    }
}

impl Sub for StreamTime {
    type Output = i64;

    fn sub(self, other: StreamTime) -> i64 {
        self.0 as i64 - other.0 as i64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_samples() {
        assert_eq!(
            StreamTime::from_samples(768_000, 768_000.0),
            StreamTime(1_000_000)
        );
        assert_eq!(StreamTime::from_samples(4096, 768_000.0), StreamTime(5333));
    }
}
