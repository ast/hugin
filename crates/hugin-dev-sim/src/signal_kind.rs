/// What a simulated signal looks like.
#[derive(Debug, Clone, PartialEq)]
pub enum SignalKind {
    /// An unmodulated carrier.
    Carrier,
    /// Amplitude modulation by a single tone. `depth` is 0..=1.
    Am { tone_hz: f64, depth: f64 },
    /// Upper sideband carrying the given audio tones; no carrier.
    Usb { tones_hz: Vec<f64> },
    /// Lower sideband carrying the given audio tones; no carrier.
    Lsb { tones_hz: Vec<f64> },
    /// On-off keyed Morse code, repeating `text`.
    Cw { wpm: f64, text: String },
}
