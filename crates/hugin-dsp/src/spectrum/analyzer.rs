use rustfft::{Fft, FftPlanner, num_complex::Complex32};
use std::sync::Arc;

use super::window::Window;

/// Power spectrum of one block of IQ samples, in dBFS per bin, with DC in the
/// centre bin.
pub struct Analyzer {
    fft: Arc<dyn Fft<f32>>,
    /// The window with everything else that is a factor per sample
    /// multiplied in: the sign that puts DC in the centre bin, and the gain
    /// that makes the bins add up to the power of the signal.
    window: Vec<f32>,
    buffer: Vec<Complex32>,
    scratch: Vec<Complex32>,
    sample_rate: f32,
}

impl Analyzer {
    pub fn new(size: usize, sample_rate: f32) -> Self {
        Self::with_window(size, sample_rate, Window::Hann)
    }

    pub fn with_window(size: usize, sample_rate: f32, window: Window) -> Self {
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
            sample_rate,
        }
    }

    pub fn size(&self) -> usize {
        self.buffer.len()
    }

    pub fn dc_bin(&self) -> usize {
        self.size() / 2
    }

    /// Bin index for a frequency in `-sample_rate/2 ..= sample_rate/2`,
    /// relative to the centre frequency.
    pub fn bin(&self, frequency: f32) -> usize {
        assert!(
            frequency.abs() <= self.sample_rate / 2.0,
            "Frequency must be in the range [-sample_rate/2, sample_rate/2]"
        );

        let offset = (frequency / self.sample_rate * self.size() as f32).round() as isize;
        let bin = (self.dc_bin() as isize + offset).clamp(0, self.size() as isize - 1);
        bin as usize
    }

    /// Frequency of a bin relative to the centre frequency.
    pub fn frequency(&self, bin: usize) -> f32 {
        assert!(bin < self.size(), "Bin index out of bounds");

        (bin as f32 - self.dc_bin() as f32) * self.sample_rate / self.size() as f32
    }

    /// Like `process`, but gives linear power (1.0 is 0 dBFS) and so avoids
    /// a logarithm per bin. For callers that reduce many bins to few before
    /// converting to dB.
    pub fn process_power(&mut self, input: &[Complex32], output: &mut [f32]) {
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

    /// `input` and `output` must both be `size()` long. Bins with no power
    /// at all come out as negative infinity.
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

        // The window also centres DC and sets the level.
        for ((dst, &sample), &w) in self.buffer.iter_mut().zip(input).zip(&self.window) {
            *dst = sample * w;
        }

        self.fft
            .process_with_scratch(&mut self.buffer, &mut self.scratch);

        for (out, sample) in output.iter_mut().zip(&self.buffer) {
            // 10 because the magnitude is already squared; log10(0) is -inf.
            *out = 10.0 * sample.norm_sqr().log10();
        }
    }
}

// Test
#[cfg(test)]
mod tests {
    use super::*;

    use hugin_testsig::ComplexOscillator;
    use rustfft::{FftPlanner, num_complex::Complex};

    #[test]
    fn test_analyzer_creation() {
        // Perform a forward FFT of size 1234

        let mut planner = FftPlanner::new();
        let fft = planner.plan_fft_forward(2048);

        let mut buffer = vec![
            Complex {
                re: 0.0f32,
                im: 0.0f32
            };
            2048
        ];
        fft.process(&mut buffer);
    }

    // Test process
    #[test]
    fn test_analyzer_bin_frequency() {
        let size = 32768; // Must be a power of two
        let sample_rate = 768_000f32; // Sample rate in Hz

        let analyzer = Analyzer::new(size, sample_rate);

        // Test bin calculation

        let bin = analyzer.bin(50_000.0f32);
        let frequency = analyzer.frequency(bin);

        assert!(
            (frequency - 50_000f32).abs() < 10.0,
            "Frequency should match input frequency"
        );
    }

    // Test process
    #[test]
    fn test_analyzer_process() {
        let size = 32768; // Must be a power of two
        let sample_rate = 768_000f32; // Sample rate in Hz

        let osc = ComplexOscillator::new(50_000f32, sample_rate);

        // Input to the analyzer
        let input: Vec<Complex32> = osc.take(size).collect();
        let mut output = vec![f32::default(); size];

        let mut analyzer = Analyzer::new(size, sample_rate);

        // Process the input through the analyzer
        analyzer.process(&input, &mut output);

        assert_eq!(output.len(), size);

        // Find the max value in the output and its index
        let (max_bin, max_value) = output.iter().enumerate().fold(
            (0, f32::NEG_INFINITY),
            |(max_idx, max_val), (idx, &val)| {
                if val > max_val {
                    (idx, val)
                } else {
                    (max_idx, max_val)
                }
            },
        );

        // Check that max value is close to 0 dB
        assert!(
            max_value > -3.0 && max_value < 1.0,
            "Max value in output should be close to 0 dB, found: {}",
            max_value
        );

        // Calculate frequency for max_bin
        let frequency = analyzer.frequency(max_bin);

        // Check that frequency is close to 50 kHz
        assert!(
            (frequency - 50_000.0).abs() < 10.0,
            "Frequency at max bin should be close to 50 kHz, found: {}",
            frequency
        );
    }

    /// A carrier of full scale on the centre of a bin.
    fn carrier(size: usize, bin_from_dc: isize) -> Vec<Complex32> {
        (0..size)
            .map(|n| {
                let turns = (bin_from_dc * n as isize).rem_euclid(size as isize) as f64
                    / size as f64;
                let (im, re) = (std::f64::consts::TAU * turns).sin_cos();
                Complex32::new(re as f32, im as f32)
            })
            .collect()
    }

    #[test]
    fn a_carrier_reads_its_level_less_the_windows_loss() {
        let size = 4096;
        for window in [Window::Hann, Window::Hamming, Window::BlackmanHarris] {
            let mut analyzer = Analyzer::with_window(size, 48_000.0, window);
            let mut power = vec![0.0; size];
            analyzer.process_power(&carrier(size, 300), &mut power);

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
            let coherent: f64 =
                (0..size).map(|n| window.value(n, size)).sum::<f64>() / size as f64;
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
            let mut analyzer = Analyzer::with_window(size, 48_000.0, window);
            let mut power = vec![0.0; size];
            analyzer.process_power(&input, &mut power);
            let out_power: f64 = power.iter().map(|&p| p as f64).sum();
            let db = 10.0 * (out_power / in_power).log10();
            assert!(db.abs() < 0.2, "{window:?}: {db} dB off");
        }
    }

    #[test]
    fn decibels_are_the_logarithm_of_the_power() {
        let size = 1024;
        let input = carrier(size, -37);
        let mut analyzer = Analyzer::new(size, 48_000.0);
        let mut power = vec![0.0; size];
        let mut db = vec![0.0; size];
        analyzer.process_power(&input, &mut power);
        analyzer.process(&input, &mut db);
        for (bin, (&p, &d)) in power.iter().zip(&db).enumerate() {
            assert_eq!(10.0 * p.log10(), d, "bin {bin}");
        }
    }
}
