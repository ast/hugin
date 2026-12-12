use crate::Stage;
use num_complex::Complex32;

/// FIR filter with complex taps, for one-sided and off-centre passbands.
#[derive(Debug, Clone)]
pub struct ComplexFir {
    /// Impulse response, last tap first, to line up with a window of
    /// samples that has the oldest first.
    reversed: Vec<Complex32>,
    /// Unconsumed history followed by new input.
    scratch: Vec<Complex32>,
}

impl ComplexFir {
    /// `taps` is the impulse response; `taps[0]` applies to the newest sample.
    pub fn new(mut taps: Vec<Complex32>) -> Self {
        assert!(!taps.is_empty(), "a filter needs at least one tap");
        taps.reverse();
        let scratch = vec![Complex32::default(); taps.len() - 1];
        ComplexFir {
            reversed: taps,
            scratch,
        }
    }

    pub fn len(&self) -> usize {
        self.reversed.len()
    }

    pub fn is_empty(&self) -> bool {
        false
    }
}

impl Stage<Complex32, Complex32> for ComplexFir {
    fn process(&mut self, input: &[Complex32], out: &mut Vec<Complex32>) {
        self.scratch.extend_from_slice(input);
        out.reserve(input.len());
        for window in self.scratch.windows(self.reversed.len()) {
            let mut acc = Complex32::default();
            for (&h, &x) in self.reversed.iter().zip(window) {
                acc += h * x;
            }
            out.push(acc);
        }
        self.scratch.drain(..input.len());
    }

    fn reset(&mut self) {
        self.scratch.fill(Complex32::default());
    }

    fn delay(&self) -> f64 {
        (self.reversed.len() - 1) as f64 / 2.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::design::kaiser::kaiser_bandpass;
    use crate::testutil::{tone_amplitude, tones};

    const RATE: f64 = 12_000.0;

    fn db(amplitude: f64) -> f64 {
        20.0 * amplitude.max(1e-12).log10()
    }

    #[test]
    fn impulse_response_is_the_taps() {
        let taps = vec![
            Complex32::new(1.0, 0.0),
            Complex32::new(0.0, 2.0),
            Complex32::new(-3.0, 0.0),
        ];
        let mut fir = ComplexFir::new(taps.clone());
        let mut out = Vec::new();
        let mut impulse = vec![Complex32::default(); 5];
        impulse[0] = Complex32::new(1.0, 0.0);
        fir.process(&impulse, &mut out);
        assert_eq!(&out[..3], taps.as_slice());
        assert_eq!(out[3], Complex32::default());
    }

    #[test]
    fn one_sided_passband() {
        // An upper-sideband voice filter.
        let taps = kaiser_bandpass(RATE, 100.0, 2800.0, 300.0, 60.0);
        let measure = |freq: f64| {
            let mut out = Vec::new();
            ComplexFir::new(taps.clone()).process(&tones(&[(freq, 1.0)], RATE, 6000), &mut out);
            db(tone_amplitude(&out[out.len() - 2048..], RATE, freq))
        };
        for freq in [300.0, 1000.0, 2600.0] {
            assert!(
                measure(freq).abs() < 0.05,
                "{freq} Hz passed at {:.2} dB",
                measure(freq)
            );
        }
        assert!(
            (measure(100.0) + 6.0).abs() < 0.5,
            "edge at {:.2} dB",
            measure(100.0)
        );
        for freq in [-100.0, -1000.0, -2600.0, 3000.0, 5000.0] {
            assert!(
                measure(freq) < -57.0,
                "{freq} Hz leaked at {:.1} dB",
                measure(freq)
            );
        }
    }

    #[test]
    fn block_size_does_not_change_the_output() {
        let taps = kaiser_bandpass(RATE, -250.0, 250.0, 150.0, 60.0);
        let input = tones(&[(100.0, 0.5), (3000.0, 0.5)], RATE, 2000);
        let mut whole = Vec::new();
        ComplexFir::new(taps.clone()).process(&input, &mut whole);
        assert_eq!(whole.len(), input.len());
        for chunk in [1, 17, 960] {
            let mut fir = ComplexFir::new(taps.clone());
            let mut pieces = Vec::new();
            for block in input.chunks(chunk) {
                fir.process(block, &mut pieces);
            }
            assert_eq!(pieces, whole, "chunk size {chunk}");
        }
    }
}
