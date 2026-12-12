use serde::{Deserialize, Serialize};

/// Which per-bin statistics a spectrum subscription carries. Each selected
/// trace adds one byte per bin to every frame, in the order max, avg, min.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Traces {
    pub max: bool,
    pub avg: bool,
    pub min: bool,
}

impl Traces {
    pub const MAX: Traces = Traces {
        max: true,
        avg: false,
        min: false,
    };

    pub fn count(&self) -> usize {
        self.max as usize + self.avg as usize + self.min as usize
    }
}
