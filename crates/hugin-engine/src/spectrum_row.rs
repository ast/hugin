use hugin_buf::Shared;
use hugin_types::StreamTime;
use std::fmt;

/// One full-resolution row of the wideband spectrum.
pub struct SpectrumRow {
    /// Stream time of the first sample in the FFT window.
    pub t: StreamTime,
    /// Time until the next row, in microseconds.
    pub dur_us: u32,
    pub center_hz: f64,
    pub sample_rate: f64,
    /// The first row after a gap in the samples or a retune.
    pub discontinuity: bool,
    /// Linear power per bin (1.0 is 0 dBFS), DC in bin `len / 2`. Pooled:
    /// a row is megabytes at large FFT sizes.
    pub power: Shared<f32>,
}

impl fmt::Debug for SpectrumRow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SpectrumRow")
            .field("t", &self.t)
            .field("dur_us", &self.dur_us)
            .field("center_hz", &self.center_hz)
            .field("sample_rate", &self.sample_rate)
            .field("discontinuity", &self.discontinuity)
            .field("bins", &self.power.len())
            .finish()
    }
}
