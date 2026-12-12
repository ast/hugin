use hugin_types::StreamTime;

/// One full-resolution row of the wideband spectrum.
#[derive(Debug, Clone, PartialEq)]
pub struct SpectrumRow {
    /// Stream time of the first sample in the FFT window.
    pub t: StreamTime,
    /// Time until the next row, in microseconds.
    pub dur_us: u32,
    pub center_hz: f64,
    pub sample_rate: f64,
    /// The first row after a gap in the samples or a retune.
    pub discontinuity: bool,
    /// dBFS per bin, DC in bin `len / 2`.
    pub db: Vec<f32>,
}
