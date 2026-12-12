//! Signal generation and measurement for tests.

use num_complex::{Complex32, Complex64};
use std::f64::consts::TAU;

/// A sum of complex tones, each given as `(frequency in Hz, amplitude)`.
pub fn tones(tones: &[(f64, f64)], rate: f64, n: usize) -> Vec<Complex32> {
    let mut out = vec![Complex64::new(0.0, 0.0); n];
    for &(freq, amplitude) in tones {
        let turns_per_sample = freq / rate;
        let rot = Complex64::from_polar(1.0, TAU * turns_per_sample);
        let mut cur = Complex64::new(1.0, 0.0);
        for (i, x) in out.iter_mut().enumerate() {
            if i % 1024 == 0 {
                // Exact phase, so the recurrence cannot drift.
                cur = Complex64::from_polar(1.0, TAU * (turns_per_sample * i as f64).fract());
            }
            *x += cur * amplitude;
            cur *= rot;
        }
    }
    out.iter()
        .map(|x| Complex32::new(x.re as f32, x.im as f32))
        .collect()
}

/// Amplitude of the tone at `freq` in `signal`, measured through a
/// Blackman-Harris window so that other tones leak in at below -90 dB.
pub fn tone_amplitude(signal: &[Complex32], rate: f64, freq: f64) -> f64 {
    let n = signal.len();
    let mut acc = Complex64::new(0.0, 0.0);
    let mut window_sum = 0.0;
    for (i, x) in signal.iter().enumerate() {
        let a = TAU * i as f64 / (n - 1) as f64;
        let w = 0.35875 - 0.48829 * a.cos() + 0.14128 * (2.0 * a).cos() - 0.01168 * (3.0 * a).cos();
        let lo = Complex64::from_polar(1.0, -TAU * (freq / rate * i as f64).fract());
        acc += Complex64::new(x.re as f64, x.im as f64) * lo * w;
        window_sum += w;
    }
    acc.norm() / window_sum
}
