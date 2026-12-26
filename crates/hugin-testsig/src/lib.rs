//! Signal generation and measurement for the tests of the DSP crates.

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
    line(
        signal
            .iter()
            .map(|x| Complex64::new(x.re as f64, x.im as f64)),
        rate,
        freq,
    )
}

/// Level in dB of the tone at `freq` in real audio, where 0 dB is a cosine
/// of amplitude one. Measured as `tone_amplitude` does.
pub fn level_db(audio: &[f32], rate: f64, freq: f64) -> f64 {
    let amplitude = line(
        audio.iter().map(|&x| Complex64::new(x as f64, 0.0)),
        rate,
        freq,
    );
    // A real cosine splits evenly between +freq and -freq; at 0 Hz the two
    // halves coincide.
    let split = if freq == 0.0 { 1.0 } else { 2.0 };
    db(split * amplitude)
}

/// An amplitude in dB, with a floor at -240 dB.
pub fn db(amplitude: f64) -> f64 {
    20.0 * amplitude.max(1e-12).log10()
}

fn line(signal: impl ExactSizeIterator<Item = Complex64>, rate: f64, freq: f64) -> f64 {
    let n = signal.len();
    let mut acc = Complex64::new(0.0, 0.0);
    let mut window_sum = 0.0;
    for (i, x) in signal.enumerate() {
        let a = TAU * i as f64 / (n - 1) as f64;
        let w = 0.35875 - 0.48829 * a.cos() + 0.14128 * (2.0 * a).cos() - 0.01168 * (3.0 * a).cos();
        acc += x * Complex64::from_polar(w, -TAU * (freq / rate * i as f64).fract());
        window_sum += w;
    }
    acc.norm() / window_sum
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tone_is_measured_at_its_level_and_nowhere_else() {
        let signal = tones(&[(1_000.0, 0.5), (3_000.0, 0.01)], 48_000.0, 4800);
        assert!((db(tone_amplitude(&signal, 48_000.0, 1_000.0)) - db(0.5)).abs() < 0.01);
        assert!((db(tone_amplitude(&signal, 48_000.0, 3_000.0)) - db(0.01)).abs() < 0.01);
        assert!(db(tone_amplitude(&signal, 48_000.0, 7_000.0)) < -90.0);

        let audio: Vec<f32> = signal.iter().map(|x| x.re).collect();
        assert!((level_db(&audio, 48_000.0, 1_000.0) - db(0.5)).abs() < 0.01);
    }
}
