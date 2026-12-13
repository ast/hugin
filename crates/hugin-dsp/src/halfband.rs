use crate::Stage;
use crate::design::kaiser::{kaiser_beta, kaiser_lowpass, kaiser_taps};
use crate::design::remez::equiripple_halfband;
use std::ops::{Add, Mul};

/// Decimate-by-two with a half-band FIR.
///
/// A half-band filter has `4k + 3` symmetric taps of which every second one
/// is zero, apart from the centre tap. Only the `k + 1` distinct non-zero
/// taps are stored and each is applied to a pair of samples, so an output
/// sample costs `k + 2` multiplications instead of `4k + 3`.
#[derive(Debug, Clone)]
pub struct HalfbandDecimator<T> {
    /// Taps at even offsets below the centre: `h[0], h[2], …`.
    half: Vec<f32>,
    center: f32,
    /// Full filter length.
    len: usize,
    /// Unconsumed history followed by new input.
    scratch: Vec<T>,
}

impl<T: Copy + Default> HalfbandDecimator<T> {
    /// Builds a decimator from a complete half-band impulse response.
    ///
    /// Panics if `taps` does not have the half-band structure.
    pub fn new(taps: &[f32]) -> Self {
        let len = taps.len();
        assert!(
            len % 4 == 3,
            "a half-band filter has 4k + 3 taps, got {len}"
        );
        let center = (len - 1) / 2;
        for i in 0..center {
            assert!(
                (taps[i] - taps[len - 1 - i]).abs() < 1e-6,
                "half-band taps must be symmetric (tap {i})"
            );
            if i % 2 == 1 {
                assert!(taps[i].abs() < 1e-6, "half-band tap {i} must be zero");
            }
        }
        let half = taps[..center].iter().step_by(2).copied().collect();
        let mut decimator = HalfbandDecimator {
            half,
            center: taps[center],
            len,
            scratch: Vec::new(),
        };
        decimator.clear();
        decimator
    }

    /// Designs the shortest half-band filter for a transition width and a
    /// stopband attenuation.
    ///
    /// `transition` is the width of the transition band as a fraction of the
    /// input sample rate, centred on a quarter of it: the passband ends at
    /// `0.25 - transition/2` and the stopband starts at `0.25 + transition/2`.
    /// `att_db` is the stopband attenuation, which the result is checked
    /// against.
    ///
    /// The design is equiripple, which is optimal. Should that fail, a
    /// Kaiser window design of the same specification is used.
    pub fn design(transition: f64, att_db: f64) -> Self {
        assert!(
            transition > 0.0 && transition < 0.5,
            "transition must be within (0, 0.5)"
        );
        let stop_edge = 0.25 + transition / 2.0;
        // The window design is the yardstick: the optimal one is never
        // longer.
        let window = Self::design_kaiser(transition, att_db);
        // A little is kept in hand for the rounding of the taps to `f32`.
        let optimal = equiripple_halfband(transition, att_db + 0.5, window.len())
            .map(|taps| taps.iter().map(|&tap| tap as f32).collect::<Vec<f32>>())
            .filter(|taps| stopband_db(taps, stop_edge) <= -att_db);
        match optimal {
            Some(taps) => Self::new(&taps),
            None => window,
        }
    }

    /// Designs a half-band filter with a Kaiser window. Kaiser's formulas
    /// are estimates and fall a few dB short for very short filters, so the
    /// design target is raised until `att_db` is met.
    pub fn design_kaiser(transition: f64, att_db: f64) -> Self {
        assert!(
            transition > 0.0 && transition < 0.5,
            "transition must be within (0, 0.5)"
        );
        let stop_edge = 0.25 + transition / 2.0;
        let mut target = att_db;
        loop {
            let taps = kaiser_halfband(transition, target);
            if stopband_db(&taps, stop_edge) <= -att_db || target >= att_db + 30.0 {
                return Self::new(&taps);
            }
            target += 1.0;
        }
    }

    /// Multiplications per output sample: one for each pair of equal taps
    /// and one for the centre tap.
    pub fn multiplications(&self) -> usize {
        self.half.len() + 1
    }

    /// Full filter length, zeros included.
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        false
    }

    /// The complete impulse response.
    pub fn taps(&self) -> Vec<f32> {
        let mut taps = vec![0.0; self.len];
        for (j, &c) in self.half.iter().enumerate() {
            taps[2 * j] = c;
            taps[self.len - 1 - 2 * j] = c;
        }
        taps[(self.len - 1) / 2] = self.center;
        taps
    }

    fn clear(&mut self) {
        self.scratch.clear();
        // Two input samples complete the first window, so the first output
        // appears after the second sample, like a decimator that keeps every
        // even-numbered output.
        self.scratch.resize(self.len - 2, T::default());
    }
}

/// A complete half-band impulse response from Kaiser's design formulas.
fn kaiser_halfband(transition: f64, att_db: f64) -> Vec<f32> {
    let mut len = kaiser_taps(att_db, transition).max(3);
    while len % 4 != 3 {
        len += 1;
    }
    let h = kaiser_lowpass(len, 0.25, kaiser_beta(att_db));
    let center = (len - 1) / 2;
    let half: Vec<f64> = h[..center].iter().step_by(2).copied().collect();

    // Unity gain at DC: the centre tap is exactly one half and the remaining
    // taps, each used twice, supply the other half.
    let scale = 0.25 / half.iter().sum::<f64>();
    let mut taps = vec![0.0f32; len];
    for (j, &c) in half.iter().enumerate() {
        taps[2 * j] = (c * scale) as f32;
        taps[len - 1 - 2 * j] = (c * scale) as f32;
    }
    taps[center] = 0.5;
    taps
}

/// Largest gain, in dB, of a symmetric filter from `stop_edge` (a fraction of
/// the sample rate) up to the Nyquist frequency.
fn stopband_db(taps: &[f32], stop_edge: f64) -> f64 {
    const GRID: usize = 512;
    let center = (taps.len() - 1) as f64 / 2.0;
    let worst = (0..=GRID)
        .map(|k| {
            let f = stop_edge + (0.5 - stop_edge) * k as f64 / GRID as f64;
            let gain: f64 = taps
                .iter()
                .enumerate()
                .map(|(i, &c)| c as f64 * (std::f64::consts::TAU * f * (i as f64 - center)).cos())
                .sum();
            gain.abs()
        })
        .fold(0.0, f64::max);
    20.0 * worst.max(1e-12).log10()
}

impl<T> Stage<T, T> for HalfbandDecimator<T>
where
    T: Copy + Default + Send + Add<Output = T> + Mul<f32, Output = T>,
{
    fn process(&mut self, input: &[T], out: &mut Vec<T>) {
        self.scratch.extend_from_slice(input);
        let len = self.len;
        if self.scratch.len() < len {
            return;
        }
        let count = (self.scratch.len() - len) / 2 + 1;
        let center = (len - 1) / 2;
        out.reserve(count);
        for i in 0..count {
            let w = &self.scratch[2 * i..2 * i + len];
            let mut acc = w[center] * self.center;
            for (j, &c) in self.half.iter().enumerate() {
                acc = acc + (w[2 * j] + w[len - 1 - 2 * j]) * c;
            }
            out.push(acc);
        }
        self.scratch.drain(..2 * count);
    }

    fn reset(&mut self) {
        self.clear();
    }

    fn delay(&self) -> f64 {
        (self.len - 1) as f64 / 2.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fir::kernels::HB_35;
    use num_complex::Complex32;
    use std::f64::consts::TAU;

    fn test_signal(n: usize) -> Vec<Complex32> {
        (0..n)
            .map(|i| {
                let t = i as f32;
                Complex32::new((t * 0.37).sin() + (t * 2.9).cos() * 0.3, (t * 0.011).cos())
            })
            .collect()
    }

    #[test]
    fn matches_the_per_sample_reference() {
        let input = test_signal(4001);

        // The convolution as it is written down, at every second sample.
        let expected: Vec<Complex32> = (1..input.len())
            .step_by(2)
            .map(|n| {
                HB_35
                    .iter()
                    .enumerate()
                    .take(n + 1)
                    .map(|(k, &h)| input[n - k] * h)
                    .sum()
            })
            .collect();

        let mut out = Vec::new();
        HalfbandDecimator::new(&HB_35).process(&input, &mut out);

        assert_eq!(out.len(), expected.len());
        for (i, (a, b)) in out.iter().zip(&expected).enumerate() {
            assert!((a - b).norm() < 1e-5, "output {i}: {a} != {b}");
        }
    }

    #[test]
    fn block_size_does_not_change_the_output() {
        let input = test_signal(3000);
        let mut whole = Vec::new();
        HalfbandDecimator::new(&HB_35).process(&input, &mut whole);
        assert_eq!(whole.len(), 1500);

        for chunk in [1, 2, 3, 7, 35, 1024] {
            let mut decimator = HalfbandDecimator::new(&HB_35);
            let mut pieces = Vec::new();
            for block in input.chunks(chunk) {
                decimator.process(block, &mut pieces);
            }
            assert_eq!(pieces, whole, "chunk size {chunk}");
        }
    }

    #[test]
    fn reset_forgets_history() {
        let input = test_signal(500);
        let mut decimator = HalfbandDecimator::new(&HB_35);
        let mut first = Vec::new();
        decimator.process(&input, &mut first);
        decimator.process(&input[..33], &mut Vec::new());
        decimator.reset();
        let mut second = Vec::new();
        decimator.process(&input, &mut second);
        assert_eq!(first, second);
    }

    #[test]
    fn designed_filters_meet_their_attenuation() {
        for (transition, att) in [(0.1, 80.0), (0.25, 80.0), (0.45, 80.0), (0.1, 60.0)] {
            let decimator = HalfbandDecimator::<f32>::design(transition, att);
            let taps = decimator.taps();
            assert_eq!(taps.len() % 4, 3);
            assert_eq!(taps[(taps.len() - 1) / 2], 0.5);

            // Symmetric, so the response is real once the delay is removed.
            let center = (taps.len() - 1) as f64 / 2.0;
            let gain = |f: f64| -> f64 {
                taps.iter()
                    .enumerate()
                    .map(|(i, &c)| c as f64 * (TAU * f * (i as f64 - center)).cos())
                    .sum()
            };

            let pass_edge = 0.25 - transition / 2.0;
            for k in 0..=200 {
                let f = pass_edge * k as f64 / 200.0;
                assert!(
                    (gain(f) - 1.0).abs() < 2e-3,
                    "transition {transition}: passband gain at {f:.4} is {}",
                    gain(f)
                );
                let stop = 0.5 - f;
                let db = 20.0 * gain(stop).abs().max(1e-12).log10();
                assert!(
                    db < -(att - 0.1),
                    "transition {transition}: stopband gain at {stop:.4} is {db:.1} dB"
                );
            }
        }
    }

    #[test]
    #[should_panic(expected = "4k + 3")]
    fn wrong_length_is_refused() {
        HalfbandDecimator::<f32>::new(&[0.25, 0.5, 0.25, 0.0, 0.0]);
    }
}
