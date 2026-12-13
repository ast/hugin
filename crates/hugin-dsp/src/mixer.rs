use crate::Stage;
use num_complex::Complex32;
use std::f64::consts::TAU;

/// Samples between re-derivations of the phasor from the phase accumulator.
const RESEED_INTERVAL: usize = 256;

const TWO_POW_64: f64 = 18_446_744_073_709_551_616.0;

/// Frequency shifter: multiplies the input by `exp(j·2π·shift·n / rate)`.
///
/// The phase lives in a 64-bit accumulator, so it never drifts and the
/// frequency resolution is far below a millihertz at any sample rate. Every
/// `RESEED_INTERVAL` samples the phasor is derived from the accumulator
/// afresh; within that stretch it is that phasor turned by a table of the
/// rotations of 0, 1, 2, … steps. No sample depends on the one before, so
/// the multiplications are done with vector instructions.
#[derive(Debug, Clone)]
pub struct Mixer {
    /// Phase of the next sample.
    phase: u64,
    step: u64,
    /// The rotation of `k` steps, for every `k` below `RESEED_INTERVAL`.
    table: Vec<Complex32>,
    /// The phasor at the start of the current stretch.
    base: Complex32,
    /// Samples of the current stretch already produced.
    pos: usize,
}

impl Mixer {
    pub fn new(shift_hz: f64, sample_rate: f64) -> Self {
        let step = step_for(shift_hz, sample_rate);
        Mixer {
            phase: 0,
            step,
            table: table(step),
            base: phasor(0),
            pos: 0,
        }
    }

    /// Changes the shift frequency. The phase is continuous, so retuning a
    /// live stream is click-free.
    pub fn set_shift(&mut self, shift_hz: f64, sample_rate: f64) {
        let step = step_for(shift_hz, sample_rate);
        if step != self.step {
            self.step = step;
            self.table = table(step);
        }
        self.reseed();
    }

    fn reseed(&mut self) {
        self.base = phasor(self.phase);
        self.pos = 0;
    }
}

impl Stage<Complex32, Complex32> for Mixer {
    fn process(&mut self, input: &[Complex32], out: &mut Vec<Complex32>) {
        out.reserve(input.len());
        let mut rest = input;
        while !rest.is_empty() {
            if self.pos == RESEED_INTERVAL {
                self.reseed();
            }
            let n = rest.len().min(RESEED_INTERVAL - self.pos);
            let (head, tail) = rest.split_at(n);

            let base = self.base;
            let turns = &self.table[self.pos..self.pos + n];
            out.extend(head.iter().zip(turns).map(|(&x, &turn)| x * (base * turn)));

            self.pos += n;
            self.phase = self.phase.wrapping_add(self.step.wrapping_mul(n as u64));
            rest = tail;
        }
    }

    fn reset(&mut self) {
        self.phase = 0;
        self.reseed();
    }
}

/// Phase increment per sample, as a fraction of a turn scaled to 2^64.
fn step_for(shift_hz: f64, sample_rate: f64) -> u64 {
    let turns = (shift_hz / sample_rate).rem_euclid(1.0);
    // The cast saturates if `turns` rounds up to exactly 1.0.
    (turns * TWO_POW_64) as u64
}

fn phasor(phase: u64) -> Complex32 {
    let angle = phase as f64 * (TAU / TWO_POW_64);
    Complex32::new(angle.cos() as f32, angle.sin() as f32)
}

/// The rotations of 0, 1, 2, … steps.
fn table(step: u64) -> Vec<Complex32> {
    (0..RESEED_INTERVAL as u64)
        .map(|k| phasor(step.wrapping_mul(k)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use num_complex::Complex64;

    const ONE: Complex32 = Complex32::new(1.0, 0.0);

    #[test]
    fn matches_reference_over_a_long_run() {
        let (shift, rate) = (123_456.789, 768_000.0);
        let mut mixer = Mixer::new(shift, rate);
        let mut out = Vec::new();
        mixer.process(&vec![ONE; 2_000_000], &mut out);

        for n in (0..out.len()).step_by(997) {
            let angle = TAU * (shift / rate * n as f64).fract();
            let expected = Complex64::new(angle.cos(), angle.sin());
            let got = Complex64::new(out[n].re as f64, out[n].im as f64);
            assert!(
                (got - expected).norm() < 1e-6,
                "sample {n}: {got} != {expected}"
            );
        }
    }

    #[test]
    fn negative_shift_rotates_the_other_way() {
        let mut mixer = Mixer::new(-192_000.0, 768_000.0);
        let mut out = Vec::new();
        mixer.process(&[ONE; 4], &mut out);
        // A quarter turn clockwise per sample.
        assert!((out[1] - Complex32::new(0.0, -1.0)).norm() < 1e-6);
        assert!((out[2] - Complex32::new(-1.0, 0.0)).norm() < 1e-6);
    }

    #[test]
    fn block_size_does_not_change_the_output() {
        let input: Vec<Complex32> = (0..5000)
            .map(|n| Complex32::new(n as f32 * 1e-3, 1.0 - n as f32 * 1e-3))
            .collect();

        let mut whole = Vec::new();
        Mixer::new(1234.5, 48_000.0).process(&input, &mut whole);

        for chunk in [1, 7, 255, 256, 257, 4096] {
            let mut mixer = Mixer::new(1234.5, 48_000.0);
            let mut pieces = Vec::new();
            for block in input.chunks(chunk) {
                mixer.process(block, &mut pieces);
            }
            assert_eq!(pieces, whole, "chunk size {chunk}");
        }
    }

    #[test]
    fn retune_is_phase_continuous() {
        let rate = 48_000.0;
        let (f1, f2) = (1000.0, 3500.0);
        let mut mixer = Mixer::new(f1, rate);
        let mut out = Vec::new();
        mixer.process(&[ONE; 301], &mut out);
        mixer.set_shift(f2, rate);
        mixer.process(&[ONE; 300], &mut out);

        let (w1, w2) = ((TAU * f1 / rate) as f32, (TAU * f2 / rate) as f32);
        for n in 1..out.len() {
            let advance = (out[n] * out[n - 1].conj()).arg();
            // Sample 301 is the first one after the retune; it was reached
            // from sample 300 at the old rate.
            let expected = if n <= 301 { w1 } else { w2 };
            assert!(
                (advance - expected).abs() < 1e-4,
                "sample {n}: advanced {advance}"
            );
            assert!((out[n].norm() - 1.0).abs() < 1e-6);
        }
    }

    /// Not a test: prints what the mixer costs. Run with
    /// `cargo test --release -p hugin-dsp mixer::tests::timing -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn timing() {
        let input = vec![ONE; 4096];
        let mut mixer = Mixer::new(123_456.789, 768_000.0);
        let mut out = Vec::with_capacity(input.len());
        let started = std::time::Instant::now();
        const BLOCKS: usize = 5000;
        for _ in 0..BLOCKS {
            out.clear();
            mixer.process(&input, &mut out);
            std::hint::black_box(&out);
        }
        let ns = started.elapsed().as_nanos() as f64 / (BLOCKS * input.len()) as f64;
        println!("mixer: {ns:.2} ns per sample");
    }
}
