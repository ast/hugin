use crate::keying::Keying;
use crate::{Scene, SignalKind};
use num_complex::{Complex32, Complex64};
use std::f64::consts::TAU;

/// One spectral line of a signal.
#[derive(Debug, Clone)]
struct Tone {
    /// Absolute frequency in Hz.
    freq_hz: f64,
    amplitude: f64,
    /// Index into `Generator::keyings`, if the tone is keyed.
    keying: Option<usize>,
}

/// Produces the samples a receiver would see of a `Scene`.
///
/// Output depends only on the scene, the sample rate, the seed and the
/// sample index, never on how the samples are split into blocks (apart from
/// the centre frequency, which is taken per block).
#[derive(Debug, Clone)]
pub struct Generator {
    tones: Vec<Tone>,
    keyings: Vec<Keying>,
    sample_rate: f64,
    /// Index of the next sample.
    position: u64,
    noise_sigma: Option<f32>,
    rng: fastrand::Rng,
}

impl Generator {
    pub fn new(scene: &Scene, sample_rate: f64, seed: u64) -> Generator {
        let mut tones = Vec::new();
        let mut keyings = Vec::new();
        for signal in &scene.signals {
            let amplitude = 10f64.powf(signal.level_dbfs / 20.0);
            let mut tone = |offset_hz: f64, amplitude: f64, keying: Option<usize>| {
                tones.push(Tone {
                    freq_hz: signal.freq_hz + offset_hz,
                    amplitude,
                    keying,
                });
            };
            match &signal.kind {
                SignalKind::Carrier => tone(0.0, amplitude, None),
                SignalKind::Am { tone_hz, depth } => {
                    // Scaled so that the envelope peaks at the stated level.
                    let carrier = amplitude / (1.0 + depth);
                    tone(0.0, carrier, None);
                    tone(*tone_hz, carrier * depth / 2.0, None);
                    tone(-*tone_hz, carrier * depth / 2.0, None);
                }
                SignalKind::Usb { tones_hz } | SignalKind::Lsb { tones_hz } => {
                    let sign = if matches!(signal.kind, SignalKind::Usb { .. }) {
                        1.0
                    } else {
                        -1.0
                    };
                    for audio_hz in tones_hz {
                        tone(sign * audio_hz, amplitude / tones_hz.len() as f64, None);
                    }
                }
                SignalKind::Cw { wpm, text } => {
                    keyings.push(Keying::new(text, *wpm));
                    tone(0.0, amplitude, Some(keyings.len() - 1));
                }
            }
        }

        // Complex noise of the given power has that power split evenly
        // between the real and imaginary parts.
        let noise_sigma = scene
            .noise_dbfs
            .map(|dbfs| (10f64.powf(dbfs / 20.0) / 2f64.sqrt()) as f32);

        Generator {
            tones,
            keyings,
            sample_rate,
            position: 0,
            noise_sigma,
            rng: fastrand::Rng::with_seed(seed),
        }
    }

    /// Index of the next sample to be generated.
    pub fn position(&self) -> u64 {
        self.position
    }

    /// Fills `out` with the next samples as seen by a receiver tuned to
    /// `center_hz`. Signals outside the receiver's bandwidth are left out, as
    /// its filters would remove them.
    pub fn fill(&mut self, center_hz: f64, out: &mut [Complex32]) {
        out.fill(Complex32::new(0.0, 0.0));
        let start = self.position;

        for tone in &self.tones {
            let offset = tone.freq_hz - center_hz;
            if offset.abs() >= self.sample_rate / 2.0 {
                continue;
            }
            let turns_per_sample = offset / self.sample_rate;
            let rot = Complex64::from_polar(1.0, TAU * turns_per_sample);
            // Exact starting phase for this block, then a short recurrence.
            let mut cur = Complex64::from_polar(
                tone.amplitude,
                TAU * (turns_per_sample * start as f64).fract(),
            );

            match tone.keying {
                None => {
                    for x in out.iter_mut() {
                        *x += Complex32::new(cur.re as f32, cur.im as f32);
                        cur *= rot;
                    }
                }
                Some(index) => {
                    let keying = &self.keyings[index];
                    for (i, x) in out.iter_mut().enumerate() {
                        let t = (start + i as u64) as f64 / self.sample_rate;
                        let keyed = cur * keying.envelope(t);
                        *x += Complex32::new(keyed.re as f32, keyed.im as f32);
                        cur *= rot;
                    }
                }
            }
        }

        if let Some(sigma) = self.noise_sigma {
            for x in out.iter_mut() {
                // Box-Muller: two uniform numbers give two independent
                // Gaussian ones.
                let radius = sigma * (-2.0 * (1.0 - self.rng.f32()).ln()).sqrt();
                let angle = std::f32::consts::TAU * self.rng.f32();
                *x += Complex32::new(radius * angle.cos(), radius * angle.sin());
            }
        }

        self.position += out.len() as u64;
    }

    /// Advances time without producing samples, as when a receiver drops
    /// them.
    pub fn skip(&mut self, samples: u64) {
        self.position += samples;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Signal;

    const RATE: f64 = 768_000.0;
    const CENTER: f64 = 7_100_000.0;

    /// Amplitude of the spectral line at `offset_hz` from the centre.
    fn line(samples: &[Complex32], offset_hz: f64) -> f64 {
        let mut acc = Complex64::new(0.0, 0.0);
        for (i, x) in samples.iter().enumerate() {
            let lo = Complex64::from_polar(1.0, -TAU * (offset_hz / RATE * i as f64).fract());
            acc += Complex64::new(x.re as f64, x.im as f64) * lo;
        }
        acc.norm() / samples.len() as f64
    }

    fn generate(scene: &Scene, center: f64, n: usize) -> Vec<Complex32> {
        let mut out = vec![Complex32::default(); n];
        Generator::new(scene, RATE, 1).fill(center, &mut out);
        out
    }

    fn scene(freq_hz: f64, level_dbfs: f64, kind: SignalKind) -> Scene {
        Scene {
            signals: vec![Signal {
                freq_hz,
                level_dbfs,
                kind,
            }],
            noise_dbfs: None,
        }
    }

    fn db(amplitude: f64) -> f64 {
        20.0 * amplitude.max(1e-12).log10()
    }

    #[test]
    fn carrier_has_the_stated_level_and_offset() {
        // 76800 samples hold whole cycles of every frequency used here.
        let out = generate(
            &scene(CENTER + 50_000.0, -20.0, SignalKind::Carrier),
            CENTER,
            76_800,
        );
        assert!((db(line(&out, 50_000.0)) + 20.0).abs() < 0.01);
        assert!(db(line(&out, -50_000.0)) < -100.0);
    }

    #[test]
    fn retuning_moves_the_signal() {
        let s = scene(CENTER + 50_000.0, -20.0, SignalKind::Carrier);
        let out = generate(&s, CENTER + 30_000.0, 76_800);
        assert!((db(line(&out, 20_000.0)) + 20.0).abs() < 0.01);
    }

    #[test]
    fn am_has_carrier_and_two_sidebands() {
        let kind = SignalKind::Am {
            tone_hz: 1000.0,
            depth: 0.8,
        };
        let out = generate(&scene(CENTER + 100_000.0, 0.0, kind), CENTER, 76_800);
        let carrier = line(&out, 100_000.0);
        assert!((carrier - 1.0 / 1.8).abs() < 1e-4);
        assert!((line(&out, 101_000.0) / carrier - 0.4).abs() < 1e-4);
        assert!((line(&out, 99_000.0) / carrier - 0.4).abs() < 1e-4);
        // The envelope peaks at full scale.
        let peak = out.iter().map(|x| x.norm()).fold(0.0, f32::max);
        assert!((peak - 1.0).abs() < 1e-3);
    }

    #[test]
    fn sidebands_are_on_the_right_side() {
        let tones = vec![700.0, 1900.0];
        let usb = generate(
            &scene(
                CENTER,
                -6.0,
                SignalKind::Usb {
                    tones_hz: tones.clone(),
                },
            ),
            CENTER,
            76_800,
        );
        assert!((db(line(&usb, 700.0)) + 12.02).abs() < 0.05);
        assert!((db(line(&usb, 1900.0)) + 12.02).abs() < 0.05);
        assert!(db(line(&usb, -700.0)) < -100.0);

        let lsb = generate(
            &scene(CENTER, -6.0, SignalKind::Lsb { tones_hz: tones }),
            CENTER,
            76_800,
        );
        assert!((db(line(&lsb, -700.0)) + 12.02).abs() < 0.05);
        assert!(db(line(&lsb, 700.0)) < -100.0);
    }

    #[test]
    fn cw_is_keyed() {
        // "E" at 20 wpm: 60 ms on, then 6 units off.
        let kind = SignalKind::Cw {
            wpm: 20.0,
            text: "E".into(),
        };
        let out = generate(&scene(CENTER + 10_000.0, -10.0, kind), CENTER, 768_000 / 4);
        let level = 10f32.powf(-10.0 / 20.0);
        let at = |seconds: f64| out[(seconds * RATE) as usize].norm();
        assert!((at(0.030) - level).abs() < 1e-4);
        assert_eq!(at(0.090), 0.0);
        assert_eq!(at(0.200), 0.0);
    }

    #[test]
    fn out_of_band_signals_are_left_out() {
        let out = generate(
            &scene(CENTER + 500_000.0, 0.0, SignalKind::Carrier),
            CENTER,
            1024,
        );
        assert!(out.iter().all(|x| x.norm() == 0.0));
    }

    #[test]
    fn noise_has_the_stated_power() {
        let s = Scene {
            signals: vec![],
            noise_dbfs: Some(-40.0),
        };
        let out = generate(&s, CENTER, 200_000);
        let power: f64 = out.iter().map(|x| x.norm_sqr() as f64).sum::<f64>() / out.len() as f64;
        assert!(
            (10.0 * power.log10() + 40.0).abs() < 0.1,
            "noise power {}",
            10.0 * power.log10()
        );
        let mean: Complex64 = out
            .iter()
            .map(|x| Complex64::new(x.re as f64, x.im as f64))
            .sum::<Complex64>()
            / out.len() as f64;
        assert!(mean.norm() < 1e-4);
    }

    #[test]
    fn block_size_and_seed_determine_nothing_and_everything() {
        let s = Scene::forty_metres();
        let whole = generate(&s, CENTER, 10_000);

        let mut generator = Generator::new(&s, RATE, 1);
        let mut pieces = vec![Complex32::default(); 10_000];
        for block in pieces.chunks_mut(777) {
            generator.fill(CENTER, block);
        }
        assert_eq!(generator.position(), 10_000);
        for (i, (a, b)) in pieces.iter().zip(&whole).enumerate() {
            assert!((a - b).norm() < 1e-6, "sample {i} differs: {a} vs {b}");
        }

        let mut other_seed = vec![Complex32::default(); 10_000];
        Generator::new(&s, RATE, 2).fill(CENTER, &mut other_seed);
        assert_ne!(other_seed, whole);
    }

    #[test]
    fn skip_keeps_time_moving() {
        let s = scene(CENTER + 1000.0, 0.0, SignalKind::Carrier);
        let whole = generate(&s, CENTER, 2000);

        let mut generator = Generator::new(&s, RATE, 1);
        generator.skip(1000);
        let mut tail = vec![Complex32::default(); 1000];
        generator.fill(CENTER, &mut tail);
        for (a, b) in tail.iter().zip(&whole[1000..]) {
            assert!((a - b).norm() < 1e-6);
        }
    }
}
