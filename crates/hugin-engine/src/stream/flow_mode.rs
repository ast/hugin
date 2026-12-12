/// What happens when a consumer cannot keep up with the source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlowMode {
    /// For live receivers: the source never waits. A full queue drops the
    /// frame for that consumer; an empty pool drops it for everyone.
    Realtime,
    /// For files and bounded simulations: the source waits, nothing is
    /// dropped, and results are reproducible.
    Lossless,
}
