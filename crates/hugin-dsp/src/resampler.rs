use crate::Stage;
use crate::design::kaiser::{kaiser_beta, kaiser_lowpass, kaiser_taps};
use crate::fir::dot_product;
use std::ops::{Add, Mul};

/// Number of polyphase branches. Output instants between two branches are
/// linearly interpolated.
const PHASES: usize = 128;

/// Fraction of the output Nyquist band that is kept flat and free of
/// aliases; the rest is transition band.
const USABLE: f64 = 0.8;

/// Arbitrary-ratio downsampler for ratios between one half and one.
///
/// A polyphase filter bank evaluates the band-limited input at any instant,
/// so the output rate does not have to be a rational multiple of the input
/// rate. Signals within `USABLE` of the output Nyquist frequency pass
/// unchanged, and nothing aliases onto them.
#[derive(Debug, Clone)]
pub struct Resampler<T> {
    /// `PHASES + 1` rows of `taps` coefficients, each oldest sample first.
    /// Row `p` evaluates the input `p / PHASES` of a sample after the newest
    /// sample in the window.
    bank: Vec<f32>,
    taps: usize,
    /// Input samples per output sample.
    step: f64,
    /// The next output lies `frac` of a sample after `scratch[index]`.
    frac: f64,
    index: usize,
    /// Unconsumed history followed by new input.
    scratch: Vec<T>,
}

impl<T: Copy + Default> Resampler<T> {
    /// `ratio` is output rate over input rate, within `0.5..=1.0`. `att_db`
    /// is the attenuation of anything that would alias into the usable band.
    pub fn new(ratio: f64, att_db: f64) -> Self {
        assert!(
            (0.5..=1.0).contains(&ratio),
            "resampling ratio {ratio} is outside 0.5..=1.0"
        );

        // Designed at PHASES times the input rate. The usable band ends at
        // USABLE/2 of the output rate and its first alias begins at
        // (1 - USABLE/2) of the output rate.
        let cutoff = 0.5 * ratio / PHASES as f64;
        let transition = (1.0 - USABLE) * ratio / PHASES as f64;
        let taps = kaiser_taps(att_db, transition).div_ceil(PHASES).max(2);
        let mut h = kaiser_lowpass(taps * PHASES, cutoff, kaiser_beta(att_db));
        // Row PHASES reads one tap past the end.
        h.push(0.0);

        let mut bank = Vec::with_capacity((PHASES + 1) * taps);
        for phase in 0..=PHASES {
            // `j` counts back from the newest sample in the window.
            let row: Vec<f64> = (0..taps).rev().map(|j| h[j * PHASES + phase]).collect();
            let sum: f64 = row.iter().sum();
            bank.extend(row.iter().map(|&c| (c / sum) as f32));
        }

        let mut resampler = Resampler {
            bank,
            taps,
            step: 1.0 / ratio,
            frac: 0.0,
            index: 0,
            scratch: Vec::new(),
        };
        resampler.clear();
        resampler
    }

    /// Filter taps applied per output sample and branch.
    pub fn taps(&self) -> usize {
        self.taps
    }

    fn clear(&mut self) {
        self.scratch.clear();
        self.scratch.resize(self.taps - 1, T::default());
        self.index = self.taps - 1;
        self.frac = 0.0;
    }
}

impl<T> Stage<T, T> for Resampler<T>
where
    T: Copy + Default + Send + Add<Output = T> + Mul<f32, Output = T>,
{
    fn process(&mut self, input: &[T], out: &mut Vec<T>) {
        self.scratch.extend_from_slice(input);
        let taps = self.taps;

        while self.index < self.scratch.len() {
            let position = self.frac * PHASES as f64;
            let phase = position as usize;
            let blend = (position - phase as f64) as f32;

            let window = &self.scratch[self.index + 1 - taps..=self.index];
            let lower = dot_product(&self.bank[phase * taps..(phase + 1) * taps], window);
            let upper = dot_product(&self.bank[(phase + 1) * taps..(phase + 2) * taps], window);
            out.push(lower * (1.0 - blend) + upper * blend);

            self.frac += self.step;
            let whole = self.frac as usize;
            self.index += whole;
            self.frac -= whole as f64;
        }

        // Keep the `taps - 1` samples before the next output's newest sample.
        // `step` is below two and `taps` at least two, so this never reaches
        // past the end.
        let consumed = self.index + 1 - taps;
        self.scratch.drain(..consumed);
        self.index = taps - 1;
    }

    fn reset(&mut self) {
        self.clear();
    }

    fn delay(&self) -> f64 {
        (self.taps * PHASES - 1) as f64 / 2.0 / PHASES as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{tone_amplitude, tones};
    use num_complex::Complex32;

    const IN_RATE: f64 = 19_531.25;
    const OUT_RATE: f64 = 12_000.0;

    fn resample(input: &[Complex32]) -> Vec<Complex32> {
        let mut out = Vec::new();
        Resampler::new(OUT_RATE / IN_RATE, 80.0).process(input, &mut out);
        out
    }

    #[test]
    fn output_count_follows_the_ratio() {
        let out = resample(&tones(&[(1000.0, 1.0)], IN_RATE, 100_000));
        let expected = 100_000.0 * OUT_RATE / IN_RATE;
        assert!(
            (out.len() as f64 - expected).abs() <= 1.0,
            "{} outputs",
            out.len()
        );
    }

    #[test]
    fn passband_tones_keep_frequency_and_level() {
        for f in [0.0, 1000.0, -2500.0, 4700.0] {
            let out = resample(&tones(&[(f, 1.0)], IN_RATE, 20_000));
            let steady = &out[out.len() - 4096..];
            let db = 20.0 * tone_amplitude(steady, OUT_RATE, f).log10();
            assert!(db.abs() < 0.02, "tone at {f} Hz came out at {db:.3} dB");
        }
    }

    #[test]
    fn aliases_into_the_usable_band_are_rejected() {
        // Usable band is ±4800 Hz; anything from 7200 Hz up would fold into it.
        for f in [7300.0, 8200.0, -9000.0, 9700.0] {
            let out = resample(&tones(&[(f, 1.0)], IN_RATE, 20_000));
            let steady = &out[out.len() - 4096..];
            let alias = f - OUT_RATE * f64::signum(f);
            let db = 20.0 * tone_amplitude(steady, OUT_RATE, alias).max(1e-12).log10();
            assert!(
                db < -75.0,
                "tone at {f} Hz aliased to {alias} Hz at {db:.1} dB"
            );
        }
    }

    #[test]
    fn block_size_does_not_change_the_output() {
        let input = tones(&[(1000.0, 0.5), (-3000.0, 0.5)], IN_RATE, 5000);
        let whole = resample(&input);
        for chunk in [1, 3, 64, 1000] {
            let mut resampler = Resampler::new(OUT_RATE / IN_RATE, 80.0);
            let mut pieces = Vec::new();
            for block in input.chunks(chunk) {
                resampler.process(block, &mut pieces);
            }
            assert_eq!(pieces, whole, "chunk size {chunk}");
        }
    }

    #[test]
    fn extreme_ratios_work() {
        for ratio in [0.5, 0.75, 1.0] {
            let input = tones(&[(500.0, 1.0)], 24_000.0, 20_000);
            let mut out = Vec::new();
            Resampler::new(ratio, 80.0).process(&input, &mut out);
            let steady = &out[out.len() - 2048..];
            let db = 20.0 * tone_amplitude(steady, 24_000.0 * ratio, 500.0).log10();
            assert!(db.abs() < 0.02, "ratio {ratio}: {db:.3} dB");
        }
    }
}
