/// The spectrum the display wants from the engine.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpectrumRequest {
    pub f_lo: f64,
    pub f_hi: f64,
    pub bins: u16,
}
