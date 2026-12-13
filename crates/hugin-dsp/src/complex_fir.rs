use crate::Stage;
use num_complex::Complex32;

/// A change of taps in progress: the output moves gradually from the old
/// taps to the new ones.
#[derive(Debug, Clone)]
struct Fade {
    /// The taps being left, last tap first.
    from: Vec<Complex32>,
    /// Output samples produced since the change.
    done: usize,
    /// Output samples the change takes.
    total: usize,
}

impl Fade {
    /// Share of the new taps in the next output sample: a raised cosine
    /// from 0 to 1, reaching neither end.
    fn weight(&self) -> f32 {
        let position = (self.done + 1) as f32 / (self.total + 1) as f32;
        0.5 - 0.5 * (std::f32::consts::PI * position).cos()
    }
}

/// FIR filter with complex taps, for one-sided and off-centre passbands.
///
/// The taps can be replaced while the filter runs, without a click: see
/// [`ComplexFir::set_taps`].
#[derive(Debug, Clone)]
pub struct ComplexFir {
    /// Impulse response, last tap first, to line up with a window of
    /// samples that has the oldest first.
    reversed: Vec<Complex32>,
    /// Unconsumed history followed by new input.
    scratch: Vec<Complex32>,
    fade: Option<Fade>,
    /// Taps asked for while a fade was running, with the length of their
    /// fade; used when that fade ends.
    queued: Option<(Vec<Complex32>, usize)>,
}

fn dot(reversed: &[Complex32], window: &[Complex32]) -> Complex32 {
    let mut acc = Complex32::default();
    for (&h, &x) in reversed.iter().zip(window) {
        acc += h * x;
    }
    acc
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
            fade: None,
            queued: None,
        }
    }

    pub fn len(&self) -> usize {
        self.reversed.len()
    }

    pub fn is_empty(&self) -> bool {
        false
    }

    /// Replaces the impulse response while the filter runs. The history is
    /// kept, and over the next `fade` output samples the output moves
    /// smoothly from the old response to the new one, so a signal both
    /// responses pass is not disturbed.
    ///
    /// Taps set while an earlier change is still fading wait for it to end;
    /// only the latest of them is used.
    ///
    /// If the new response has another length the delay of the filter
    /// changes with it: the output slips in time during the fade.
    pub fn set_taps(&mut self, mut taps: Vec<Complex32>, fade: usize) {
        assert!(!taps.is_empty(), "a filter needs at least one tap");
        taps.reverse();
        if self.fade.is_some() {
            self.queued = Some((taps, fade));
        } else {
            self.begin(taps, fade);
        }
    }

    /// Starts using `reversed`. Only between blocks, when `scratch` holds
    /// history alone.
    fn begin(&mut self, reversed: Vec<Complex32>, fade: usize) {
        let from = std::mem::replace(&mut self.reversed, reversed);
        if fade > 0 && from != self.reversed {
            self.fade = Some(Fade {
                from,
                done: 0,
                total: fade,
            });
        }
        self.fit_history();
    }

    /// Samples of history the taps in use need.
    fn history(&self) -> usize {
        let fading = self.fade.as_ref().map_or(0, |fade| fade.from.len());
        self.reversed.len().max(fading) - 1
    }

    /// Makes `scratch`, holding history alone, as long as the taps in use
    /// need. Samples older than what was kept count as silence.
    fn fit_history(&mut self) {
        let needed = self.history();
        let kept = self.scratch.len();
        if kept > needed {
            self.scratch.drain(..kept - needed);
        } else {
            self.scratch.splice(
                0..0,
                std::iter::repeat_n(Complex32::default(), needed - kept),
            );
        }
    }
}

impl Stage<Complex32, Complex32> for ComplexFir {
    fn process(&mut self, input: &[Complex32], out: &mut Vec<Complex32>) {
        if self.fade.is_none()
            && let Some((taps, fade)) = self.queued.take()
        {
            self.begin(taps, fade);
        }
        let history = self.scratch.len();
        self.scratch.extend_from_slice(input);
        out.reserve(input.len());
        for i in 0..input.len() {
            // One past the newest sample this output sees.
            let end = history + i + 1;
            let new = dot(
                &self.reversed,
                &self.scratch[end - self.reversed.len()..end],
            );
            let Some(fade) = &mut self.fade else {
                out.push(new);
                continue;
            };
            let old = dot(&fade.from, &self.scratch[end - fade.from.len()..end]);
            let weight = fade.weight();
            out.push(old * (1.0 - weight) + new * weight);
            fade.done += 1;
            if fade.done == fade.total {
                self.fade = None;
            }
        }
        self.scratch.drain(..input.len());
        self.fit_history();
    }

    fn reset(&mut self) {
        // With no history there is nothing to fade from.
        self.fade = None;
        if let Some((taps, _)) = self.queued.take() {
            self.reversed = taps;
        }
        self.scratch.clear();
        self.scratch
            .resize(self.reversed.len() - 1, Complex32::default());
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

    /// Largest and smallest magnitude of a signal.
    fn envelope(signal: &[Complex32]) -> (f32, f32) {
        signal.iter().fold((0.0f32, f32::MAX), |(max, min), z| {
            (max.max(z.norm()), min.min(z.norm()))
        })
    }

    #[test]
    fn changing_the_width_does_not_disturb_a_passed_signal() {
        let wide = kaiser_bandpass(RATE, 100.0, 2800.0, 300.0, 60.0);
        let narrow = kaiser_bandpass(RATE, 300.0, 1800.0, 300.0, 60.0);
        assert_eq!(wide.len(), narrow.len());
        // 1 kHz is passed by both; 2.5 kHz only by the wide one.
        let input = tones(&[(1000.0, 0.5)], RATE, 6000);
        let mut fir = ComplexFir::new(wide.clone());
        let mut out = Vec::new();
        fir.process(&input[..3000], &mut out);
        fir.set_taps(narrow.clone(), 120);
        fir.process(&input[3000..], &mut out);

        // A complex tone has a constant magnitude: any click shows in it.
        let (max, min) = envelope(&out[2000..]);
        assert!(
            (max / 0.5 - 1.0).abs() < 0.002 && (min / 0.5 - 1.0).abs() < 0.002,
            "magnitude went from {min} to {max} across the change"
        );
        // And its phase advances evenly: no jump in time.
        let step = Complex32::from_polar(1.0, std::f32::consts::TAU * 1000.0 / RATE as f32);
        for pair in out[2000..].windows(2) {
            assert!((pair[1] - pair[0] * step).norm() < 0.002);
        }

        // After the fade the filter is the new one, exactly.
        let mut fresh = ComplexFir::new(narrow);
        let mut expected = Vec::new();
        fresh.process(&input, &mut expected);
        assert_eq!(out[3000 + 120..], expected[3000 + 120..]);
    }

    #[test]
    fn a_signal_leaving_the_passband_fades_out() {
        let wide = kaiser_bandpass(RATE, 100.0, 2800.0, 300.0, 60.0);
        let narrow = kaiser_bandpass(RATE, 300.0, 1800.0, 300.0, 60.0);
        let input = tones(&[(2500.0, 0.5)], RATE, 6000);
        let mut fir = ComplexFir::new(wide);
        let mut out = Vec::new();
        fir.process(&input[..3000], &mut out);
        fir.set_taps(narrow, 120);
        fir.process(&input[3000..], &mut out);
        // Monotonically down over the fade, never a jump.
        for pair in out[3000..3120].windows(2) {
            let (before, after) = (pair[0].norm(), pair[1].norm());
            assert!(after <= before + 1e-4 && before - after < 0.02);
        }
        assert!(out[3200..].iter().all(|z| z.norm() < 0.001));
    }

    #[test]
    fn changes_during_a_fade_wait_for_it() {
        let a = kaiser_bandpass(RATE, 100.0, 2800.0, 300.0, 60.0);
        let b = kaiser_bandpass(RATE, 200.0, 2000.0, 300.0, 60.0);
        let c = kaiser_bandpass(RATE, 300.0, 1500.0, 300.0, 60.0);
        let last = kaiser_bandpass(RATE, 400.0, 1400.0, 150.0, 60.0);
        assert_ne!(last.len(), a.len());
        let input = tones(&[(1000.0, 0.5)], RATE, 6000);
        let mut fir = ComplexFir::new(a);
        let mut out = Vec::new();
        fir.process(&input[..2000], &mut out);
        // As when a control is dragged: several changes within one fade.
        fir.set_taps(b, 120);
        fir.process(&input[2000..2050], &mut out);
        fir.set_taps(c, 120);
        fir.set_taps(last.clone(), 120);
        for block in input[2050..].chunks(64) {
            fir.process(block, &mut out);
        }
        assert_eq!(out.len(), input.len());
        assert_eq!(fir.len(), last.len());
        let (max, min) = envelope(&out[1500..]);
        assert!(
            (max / 0.5 - 1.0).abs() < 0.01 && (min / 0.5 - 1.0).abs() < 0.01,
            "magnitude went from {min} to {max}"
        );
    }

    #[test]
    fn block_size_does_not_change_a_fade() {
        let wide = kaiser_bandpass(RATE, -1500.0, 1500.0, 300.0, 60.0);
        let narrow = kaiser_bandpass(RATE, -250.0, 250.0, 150.0, 60.0);
        let input = tones(&[(100.0, 0.5), (1000.0, 0.5)], RATE, 2000);
        let run = |chunk: usize| {
            let mut fir = ComplexFir::new(wide.clone());
            let mut out = Vec::new();
            fir.process(&input[..960], &mut out);
            fir.set_taps(narrow.clone(), 120);
            for block in input[960..].chunks(chunk) {
                fir.process(block, &mut out);
            }
            out
        };
        let whole = run(2000);
        for chunk in [1, 17, 960] {
            assert_eq!(run(chunk), whole, "chunk size {chunk}");
        }
    }

    #[test]
    fn reset_uses_the_latest_taps_at_once() {
        let wide = kaiser_bandpass(RATE, 100.0, 2800.0, 300.0, 60.0);
        let narrow = kaiser_bandpass(RATE, 300.0, 1800.0, 300.0, 60.0);
        let other = kaiser_bandpass(RATE, 300.0, 1000.0, 300.0, 60.0);
        let input = tones(&[(1000.0, 0.5)], RATE, 1000);
        let mut fir = ComplexFir::new(wide);
        fir.set_taps(other, 120);
        fir.set_taps(narrow.clone(), 120);
        fir.reset();
        let (mut out, mut expected) = (Vec::new(), Vec::new());
        fir.process(&input, &mut out);
        ComplexFir::new(narrow).process(&input, &mut expected);
        assert_eq!(out, expected);
    }
}
