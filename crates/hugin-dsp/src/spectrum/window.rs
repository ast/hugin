use std::f64::consts::PI;

/// Window function applied before the FFT.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Window {
    /// Good general choice: -31 dB sidelobes, 1.5 bin noise bandwidth.
    #[default]
    Hann,
    /// Slightly narrower main lobe than Hann, -43 dB sidelobes that do not
    /// fall off.
    Hamming,
    /// -92 dB sidelobes at the cost of a 2 bin noise bandwidth; for seeing
    /// weak signals next to strong ones.
    BlackmanHarris,
}

impl Window {
    pub fn coefficients(self, len: usize) -> Vec<f32> {
        (0..len).map(|n| self.value(n, len) as f32).collect()
    }

    /// Coefficient `n` of `len`, worked out in double precision: rounded to
    /// `f32` once, by the caller, after whatever it multiplies in.
    pub(super) fn value(self, n: usize, len: usize) -> f64 {
        if len < 2 {
            return 1.0;
        }
        let x = 2.0 * PI * n as f64 / (len - 1) as f64;
        match self {
            Window::Hann => 0.5 * (1.0 - x.cos()),
            Window::Hamming => 0.54 - 0.46 * x.cos(),
            Window::BlackmanHarris => {
                0.35875 - 0.48829 * x.cos() + 0.14128 * (2.0 * x).cos() - 0.01168 * (3.0 * x).cos()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symmetric_with_unit_peak() {
        for window in [Window::Hann, Window::Hamming, Window::BlackmanHarris] {
            let w = window.coefficients(1025);
            assert_eq!(w.len(), 1025);
            assert!((w[512] - 1.0).abs() < 1e-5, "{window:?} peak is {}", w[512]);
            for i in 0..512 {
                assert!(
                    (w[i] - w[1024 - i]).abs() < 1e-5,
                    "{window:?} is not symmetric at {i}"
                );
            }
        }
    }

    #[test]
    fn degenerate_lengths() {
        assert!(Window::Hann.coefficients(0).is_empty());
        assert_eq!(Window::Hann.coefficients(1), vec![1.0]);
    }
}
