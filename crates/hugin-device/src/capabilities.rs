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
    /// False for recordings, whose centre frequency is fixed.
    pub tunable: bool,
}
