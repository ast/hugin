//! Signal generation and measurement for tests.

use num_complex::{Complex32, Complex64};
use std::f64::consts::TAU;

/// A sum of complex tones, each given as `(frequency in Hz, amplitude)`.
pub(crate) fn tones(tones: &[(f64, f64)], rate: f64, n: usize) -> Vec<Complex32> {
    (0..n)
        .map(|i| {
            let sum: Complex64 = tones
                .iter()
                .map(|&(freq, amplitude)| {
                    Complex64::from_polar(amplitude, TAU * (freq / rate * i as f64).fract())
                })
                .sum();
            Complex32::new(sum.re as f32, sum.im as f32)
        })
        .collect()
}

/// Level in dB of the tone at `freq` in real audio, where 0 dB is a cosine
/// of amplitude one. Measured through a Blackman-Harris window.
pub(crate) fn level_db(audio: &[f32], rate: f64, freq: f64) -> f64 {
    let n = audio.len();
    let mut acc = Complex64::new(0.0, 0.0);
    let mut window_sum = 0.0;
    for (i, &x) in audio.iter().enumerate() {
        let a = TAU * i as f64 / (n - 1) as f64;
        let w = 0.35875 - 0.48829 * a.cos() + 0.14128 * (2.0 * a).cos() - 0.01168 * (3.0 * a).cos();
        acc += Complex64::from_polar(x as f64 * w, -TAU * (freq / rate * i as f64).fract());
        window_sum += w;
    }
    // A real cosine splits evenly between +freq and -freq; at 0 Hz the two
    // halves coincide.
    let split = if freq == 0.0 { 1.0 } else { 2.0 };
    20.0 * (split * acc.norm() / window_sum).max(1e-12).log10()
}
