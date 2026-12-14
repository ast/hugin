use serde::{Deserialize, Serialize};

/// A kind of signal the catalogue knows: the facts of it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KnownSignal {
    pub name: String,
    /// Its page, for reading more and for hearing and seeing it.
    pub url: String,
    /// The frequencies it is listed at, in Hz: one, several, or the two
    /// ends of a range.
    pub freqs_hz: Vec<f64>,
    /// The widths it is listed with, in Hz.
    pub bandwidths_hz: Vec<f64>,
    /// How it is received: "USB", "AM".
    pub modes: Vec<String>,
    /// How it is modulated: "FSK", "PSK".
    pub modulations: Vec<String>,
    pub locations: Vec<String>,
}

/// A width as it is read: "400 Hz", "2.4 kHz", "1.2 MHz".
pub(crate) fn width_words(hz: f64) -> String {
    if hz < 1000.0 {
        format!("{hz:.0} Hz")
    } else if hz < 1e6 {
        format!("{} kHz", trimmed(hz / 1e3))
    } else {
        format!("{} MHz", trimmed(hz / 1e6))
    }
}

/// A number with one decimal, if it has one.
fn trimmed(value: f64) -> String {
    let text = format!("{value:.1}");
    text.strip_suffix(".0").unwrap_or(&text).to_string()
}

impl KnownSignal {
    /// The lowest and highest frequency it is listed at.
    pub fn freq_range(&self) -> Option<(f64, f64)> {
        let lo = self.freqs_hz.iter().copied().fold(f64::INFINITY, f64::min);
        let hi = self.freqs_hz.iter().copied().fold(0.0, f64::max);
        (lo <= hi).then_some((lo, hi))
    }

    /// The narrowest and widest it is listed as.
    pub fn width_range(&self) -> Option<(f64, f64)> {
        let lo = self
            .bandwidths_hz
            .iter()
            .copied()
            .fold(f64::INFINITY, f64::min);
        let hi = self.bandwidths_hz.iter().copied().fold(0.0, f64::max);
        (lo <= hi).then_some((lo, hi))
    }

    /// What it is, in a line: "FSK · USB · 3 kHz wide".
    pub fn summary(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        if !self.modulations.is_empty() {
            parts.push(self.modulations.join(", "));
        }
        if !self.modes.is_empty() {
            parts.push(self.modes.join(", "));
        }
        match self.width_range() {
            Some((lo, hi)) if lo == hi => parts.push(format!("{} wide", width_words(lo))),
            Some((lo, hi)) => {
                parts.push(format!("{} to {} wide", width_words(lo), width_words(hi)))
            }
            None => {}
        }
        parts.join(" · ")
    }
}
