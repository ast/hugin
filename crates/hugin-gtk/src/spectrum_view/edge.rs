/// An edge of a channel's passband.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    /// The edge lower in frequency.
    Low,
    /// The edge higher in frequency.
    High,
}
