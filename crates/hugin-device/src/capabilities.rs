/// What an open receiver can do.
#[derive(Debug, Clone, PartialEq)]
pub struct Capabilities {
    /// Tunable centre-frequency ranges in Hz.
    pub freq_ranges: Vec<(f64, f64)>,
    /// Supported sample rates in Hz.
    pub sample_rates: Vec<f64>,
    /// False for sources that can deliver faster or slower than the sample
    /// clock, such as a file played as fast as possible.
    pub realtime: bool,
}

impl Capabilities {
    /// The frequency nearest `hz` that can be tuned to; `None` if nothing
    /// can.
    pub fn nearest(&self, hz: f64) -> Option<f64> {
        nearest_in(&self.freq_ranges, hz)
    }
}

/// The frequency nearest `hz` within one of `ranges`; `None` of no ranges.
pub fn nearest_in(ranges: &[(f64, f64)], hz: f64) -> Option<f64> {
    ranges
        .iter()
        .map(|&(low, high)| hz.clamp(low, high))
        .min_by(|a, b| (a - hz).abs().total_cmp(&(b - hz).abs()))
}
