use rustfft::{Fft, FftPlanner, num_complex::Complex32};
use std::sync::Arc;

use super::window::Window;

/// Power spectrum of one block of IQ samples: linear power per bin (1.0 is
/// 0 dBFS), with DC in the centre bin.
pub struct Analyzer {
    fft: Arc<dyn Fft<f32>>,
    /// The window with everything else that is a factor per sample
    /// multiplied in: the sign that puts DC in the centre bin, and the gain
    /// that makes the bins add up to the power of the signal.
    window: Vec<f32>,
    buffer: Vec<Complex32>,
    scratch: Vec<Complex32>,
}

impl Analyzer {
    pub fn new(size: usize, window: Window) -> Self {
        assert!(size.is_power_of_two(), "Size must be a power of two");

        let fft = FftPlanner::<f32>::new().plan_fft_forward(size);
        let scratch = vec![Complex32::default(); fft.get_inplace_scratch_len()];

        // In double precision, and rounded once at the end.
        let shape: Vec<f64> = (0..size).map(|n| window.value(n, size)).collect();
        let window_power = shape.iter().map(|&w| w * w).sum::<f64>() / size as f64;
        // The transform sums `size` samples, and the window takes away
        // `window_power` of the power: this undoes both, on the amplitude,
        // so that the squared magnitude of a bin needs no factor after it.
        let gain = 1.0 / (size as f64 * window_power.sqrt());
        // Multiplying sample `n` by (-1)^n shifts the spectrum by half the
        // sample rate, which puts DC in bin N/2 without moving anything.
        let window = shape
            .iter()
            .enumerate()
            .map(|(n, &w)| {
                let sign = if n % 2 == 0 { 1.0 } else { -1.0 };
                (sign * w * gain) as f32
            })
            .collect();

        Analyzer {
            fft,
            window,
            buffer: vec![Complex32::default(); size],
            scratch,
        }
    }

    pub fn size(&self) -> usize {
        self.buffer.len()
    }

    pub fn dc_bin(&self) -> usize {
        self.size() / 2
    }

    /// `input` and `output` must both be `size()` long. The power is linear:
    /// callers reduce many bins to few before converting to dB.
    pub fn process(&mut self, input: &[Complex32], output: &mut [f32]) {
        assert_eq!(
            input.len(),
            self.buffer.len(),
            "Input size must match FFT size"
        );
        assert_eq!(
            output.len(),
            self.buffer.len(),
            "Output size must match FFT size"
        );

        for ((dst, &sample), &w) in self.buffer.iter_mut().zip(input).zip(&self.window) {
            *dst = sample * w;
        }
        self.fft
            .process_with_scratch(&mut self.buffer, &mut self.scratch);
        for (out, sample) in output.iter_mut().zip(&self.buffer) {
            *out = sample.norm_sqr();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A carrier of full scale on the centre of a bin.
    fn carrier(size: usize, bin_from_dc: isize) -> Vec<Complex32> {
        (0..size)
            .map(|n| {
                let turns =
                    (bin_from_dc * n as isize).rem_euclid(size as isize) as f64 / size as f64;
                let (im, re) = (std::f64::consts::TAU * turns).sin_cos();
                Complex32::new(re as f32, im as f32)
            })
            .collect()
    }

    #[test]
    fn a_carrier_reads_its_level_less_the_windows_loss() {
        let size = 4096;
        for window in [Window::Hann, Window::Hamming, Window::BlackmanHarris] {
            let mut analyzer = Analyzer::new(size, window);
            let mut power = vec![0.0; size];
            analyzer.process(&carrier(size, 300), &mut power);

            let peak = analyzer.dc_bin() + 300;
            let (max_bin, _) = power
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.total_cmp(b.1))
                .unwrap();
            assert_eq!(max_bin, peak, "{window:?}");
            // Levels are right for what is spread over bins (noise), so a
            // carrier in one bin reads low by the window's coherent gain
            // over its power: 1.76 dB with Hann.
            let coherent: f64 = (0..size).map(|n| window.value(n, size)).sum::<f64>() / size as f64;
            let incoherent: f64 = (0..size)
                .map(|n| window.value(n, size).powi(2))
                .sum::<f64>()
                / size as f64;
            let expected = coherent * coherent / incoherent;
            let db = 10.0 * (power[peak] as f64 / expected).log10();
            assert!(db.abs() < 0.01, "{window:?}: {db} dB off");
        }
    }

    #[test]
    fn the_power_of_a_signal_is_the_sum_of_its_bins() {
        // What the window's power is divided out for: noise, or anything
        // else spread over the bins, adds up to its power.
        let size = 16384;
        let mut state = 1u32;
        let mut uniform = || {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 8) as f32 / (1u32 << 24) as f32 - 0.5
        };
        let input: Vec<Complex32> = (0..size)
            .map(|_| Complex32::new(uniform(), uniform()))
            .collect();
        let in_power = input.iter().map(|s| s.norm_sqr() as f64).sum::<f64>() / size as f64;

        for window in [Window::Hann, Window::Hamming, Window::BlackmanHarris] {
            let mut analyzer = Analyzer::new(size, window);
            let mut power = vec![0.0; size];
            analyzer.process(&input, &mut power);
            let out_power: f64 = power.iter().map(|&p| p as f64).sum();
            let db = 10.0 * (out_power / in_power).log10();
            assert!(db.abs() < 0.2, "{window:?}: {db} dB off");
        }
    }
}
