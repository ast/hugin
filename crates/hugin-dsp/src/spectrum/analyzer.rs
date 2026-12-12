use rustfft::{Fft, FftPlanner, num_complex::Complex32};
use std::sync::Arc;

use super::window::Window;

/// Power spectrum of one block of IQ samples, in dBFS per bin, with DC in the
/// centre bin.
pub struct Analyzer {
    fft: Arc<dyn Fft<f32>>,
    window: Vec<f32>,
    buffer: Vec<Complex32>,
    scratch: Vec<Complex32>,
    sample_rate: f32,
    correction: f32,
    /// `correction` as a factor on linear power.
    scale: f32,
}

impl Analyzer {
    pub fn new(size: usize, sample_rate: f32) -> Self {
        Self::with_window(size, sample_rate, Window::Hann)
    }

    pub fn with_window(size: usize, sample_rate: f32, window: Window) -> Self {
        assert!(size.is_power_of_two(), "Size must be a power of two");

        let fft = FftPlanner::<f32>::new().plan_fft_forward(size);
        let scratch = vec![Complex32::default(); fft.get_inplace_scratch_len()];

        let mut window = window.coefficients(size);

        // Window power
        let mut window_power: f32 = window.iter().map(|&x| x * x).sum();
        window_power /= window.len() as f32;

        // Multiply each element by (-1)^n. Effectively shifting by
        // sample rate/2 and putting the DC component in bin N/2.
        window.iter_mut().skip(1).step_by(2).for_each(|x| *x = -*x);

        // Correction for FFT length
        let fft_n_correction = -20.0 * (size as f32).log10();
        // 10 because it's already sum of squares
        let window_correction = -10.0 * window_power.log10();

        Analyzer {
            fft,
            window,
            buffer: vec![Complex32::default(); size],
            scratch,
            sample_rate,
            correction: fft_n_correction + window_correction,
            scale: 10f32.powf((fft_n_correction + window_correction) / 10.0),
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
            *out = sample.norm_sqr() * self.scale;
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

        // Apply the window (this also shifts the DC component to bin N/2)
        for ((dst, &sample), &w) in self.buffer.iter_mut().zip(input).zip(&self.window) {
            *dst = sample * w;
        }

        self.fft
            .process_with_scratch(&mut self.buffer, &mut self.scratch);

        for (out, sample) in output.iter_mut().zip(&self.buffer) {
            // 10 because the magnitude is already squared; log10(0) is -inf.
            *out = 10.0 * sample.norm_sqr().log10() + self.correction;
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
}
