use crate::Stage;
use crate::design::kaiser::{kaiser_beta, kaiser_lowpass, kaiser_taps};
use crate::fir::dot_product;

/// Images of the input spectrum are pushed this far down.
const ATTENUATION_DB: f64 = 70.0;

/// Raises the sample rate of audio by a whole factor.
///
/// Content up to 0.4 of the input rate passes unchanged; the copies of the
/// spectrum that plain sample repetition would leave are filtered out.
#[derive(Debug, Clone)]
pub struct Interpolator {
    factor: usize,
    taps: usize,
    /// `factor` rows of `taps` coefficients, each oldest sample first. Row
    /// `p` gives the output `p / factor` of a sample after the newest input.
    bank: Vec<f32>,
    /// Unconsumed history followed by new input.
    scratch: Vec<f32>,
}

impl Interpolator {
    pub fn new(factor: usize) -> Self {
        assert!(factor >= 1, "the interpolation factor must be at least one");
        if factor == 1 {
            return Interpolator {
                factor,
                taps: 1,
                bank: vec![1.0],
                scratch: Vec::new(),
            };
        }
        // Designed at the output rate: pass up to 0.4 of the input rate,
        // stop from 0.6 of it, where the first image begins.
        let transition = 0.2 / factor as f64;
        let taps = kaiser_taps(ATTENUATION_DB, transition)
            .div_ceil(factor)
            .max(2);
        let h = kaiser_lowpass(
            taps * factor,
            0.5 / factor as f64,
            kaiser_beta(ATTENUATION_DB),
        );

        let mut bank = Vec::with_capacity(factor * taps);
        for phase in 0..factor {
            let row: Vec<f64> = (0..taps).rev().map(|j| h[j * factor + phase]).collect();
            let sum: f64 = row.iter().sum();
            bank.extend(row.iter().map(|&c| (c / sum) as f32));
        }
        Interpolator {
            factor,
            taps,
            bank,
            scratch: vec![0.0; taps - 1],
        }
    }

    pub fn factor(&self) -> usize {
        self.factor
    }
}

impl Stage<f32, f32> for Interpolator {
    fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        if self.factor == 1 {
            out.extend_from_slice(input);
            return;
        }
        self.scratch.extend_from_slice(input);
        out.reserve(input.len() * self.factor);
        for window in self.scratch.windows(self.taps) {
            for row in self.bank.chunks_exact(self.taps) {
                out.push(dot_product(row, window));
            }
        }
        self.scratch.drain(..input.len());
    }

    fn reset(&mut self) {
        self.scratch.fill(0.0);
    }

    fn delay(&self) -> f64 {
        if self.factor == 1 {
            0.0
        } else {
            (self.taps * self.factor - 1) as f64 / 2.0 / self.factor as f64
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::tone_amplitude;
    use num_complex::Complex32;

    fn cosine(freq: f64, rate: f64, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| (std::f64::consts::TAU * freq * i as f64 / rate).cos() as f32)
            .collect()
    }

    /// Level in dB of a real tone, relative to a full-scale cosine.
    fn level(signal: &[f32], rate: f64, freq: f64) -> f64 {
        let complex: Vec<Complex32> = signal.iter().map(|&x| Complex32::new(x, 0.0)).collect();
        // A real cosine splits evenly between +freq and -freq.
        20.0 * (2.0 * tone_amplitude(&complex, rate, freq))
            .max(1e-12)
            .log10()
    }

    #[test]
    fn tone_is_kept_and_images_are_removed() {
        for (factor, in_rate) in [(4usize, 12_000.0), (2, 24_000.0)] {
            let out_rate = in_rate * factor as f64;
            let mut out = Vec::new();
            Interpolator::new(factor).process(&cosine(1000.0, in_rate, 4000), &mut out);
            assert_eq!(out.len(), 4000 * factor);

            let settled = &out[out.len() - 4096..];
            assert!(level(settled, out_rate, 1000.0).abs() < 0.02);
            // The first images sit either side of the input rate.
            for image in [in_rate - 1000.0, in_rate + 1000.0] {
                let leak = level(settled, out_rate, image);
                assert!(
                    leak < -65.0,
                    "x{factor}: image at {image} Hz is at {leak:.1} dB"
                );
            }
        }
    }

    #[test]
    fn factor_one_is_a_copy() {
        let input = cosine(1000.0, 48_000.0, 100);
        let mut out = Vec::new();
        Interpolator::new(1).process(&input, &mut out);
        assert_eq!(out, input);
    }

    #[test]
    fn block_size_does_not_change_the_output() {
        let input = cosine(700.0, 12_000.0, 1000);
        let mut whole = Vec::new();
        Interpolator::new(4).process(&input, &mut whole);
        for chunk in [1, 7, 240] {
            let mut interpolator = Interpolator::new(4);
            let mut pieces = Vec::new();
            for block in input.chunks(chunk) {
                interpolator.process(block, &mut pieces);
            }
            assert_eq!(pieces, whole, "chunk size {chunk}");
        }
    }
}
