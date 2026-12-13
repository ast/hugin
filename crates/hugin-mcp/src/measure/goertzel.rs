use std::f64::consts::TAU;

/// Amplitude of the tone at `freq` Hz in real audio sampled at `rate`,
/// where a cosine of amplitude one gives one. Measured through a
/// Blackman-Harris window, so tones elsewhere and a frequency that does not
/// fit the length of the audio disturb little.
pub fn tone_amplitude(audio: &[f32], rate: f64, freq: f64) -> f64 {
    let n = audio.len();
    if n < 2 {
        return 0.0;
    }
    let (mut re, mut im, mut window_sum) = (0.0, 0.0, 0.0);
    for (i, &x) in audio.iter().enumerate() {
        let a = TAU * i as f64 / (n - 1) as f64;
        let w = 0.35875 - 0.48829 * a.cos() + 0.14128 * (2.0 * a).cos() - 0.01168 * (3.0 * a).cos();
        let phase = TAU * (freq / rate * i as f64).fract();
        re += x as f64 * w * phase.cos();
        im -= x as f64 * w * phase.sin();
        window_sum += w;
    }
    // At 0 Hz the tone is its own mirror image.
    let sides = if freq == 0.0 { 1.0 } else { 2.0 };
    sides * (re * re + im * im).sqrt() / window_sum
}

/// The same in dB, where 0 dB is a full-scale cosine.
pub fn tone_level_db(audio: &[f32], rate: f64, freq: f64) -> f64 {
    to_db(tone_amplitude(audio, rate, freq))
}

/// An amplitude in dB, with a floor far below anything 16 bits can hold.
pub fn to_db(amplitude: f64) -> f64 {
    20.0 * amplitude.max(1e-12).log10()
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn tone(freq: f64, amplitude: f64, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| (amplitude * (TAU * freq * i as f64 / 48_000.0).cos()) as f32)
            .collect()
    }

    #[test]
    fn a_tone_is_measured_at_its_level() {
        let audio = tone(1000.0, 0.25, 48_000);
        assert!((tone_level_db(&audio, 48_000.0, 1000.0) - to_db(0.25)).abs() < 0.01);
        // And not where it is not.
        assert!(tone_level_db(&audio, 48_000.0, 1500.0) < -100.0);
        assert!(tone_level_db(&audio, 48_000.0, 0.0) < -100.0);
    }

    #[test]
    fn a_frequency_that_does_not_fit_the_length_is_still_measured() {
        let audio = tone(701.37, 0.1, 9600);
        assert!((tone_level_db(&audio, 48_000.0, 701.37) + 20.0).abs() < 0.05);
    }

    #[test]
    fn a_constant_is_measured_at_zero_hertz() {
        let audio = vec![0.5f32; 4800];
        assert!((tone_amplitude(&audio, 48_000.0, 0.0) - 0.5).abs() < 1e-6);
        assert_eq!(tone_amplitude(&[], 48_000.0, 100.0), 0.0);
    }
}
