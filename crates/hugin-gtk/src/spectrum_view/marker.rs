/// A channel shown on the display: its tuned frequency and the edges of its
/// passband, in Hz.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Marker {
    pub low_hz: f64,
    pub high_hz: f64,
    pub center_hz: f64,
    pub selected: bool,
}
