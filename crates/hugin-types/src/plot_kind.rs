use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlotKind {
    Line,
    /// Data is interleaved x, y pairs (e.g. a constellation).
    Scatter,
    Histogram,
}
