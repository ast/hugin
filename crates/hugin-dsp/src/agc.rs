/// Automatic gain control for audio: brings signals of very different
/// strength to the same loudness.
///
/// Follows the signal's envelope, quickly upwards and slowly downwards, and
/// scales the signal so that the envelope sits at the target level. The gain
/// is limited, so that an empty channel gives a quiet hiss instead of noise
/// at full volume.
///
/// From a standing start the envelope is not known, and following it at the
/// attack speed would send the first milliseconds out far too loud. So for
/// a moment after a start, while the filters before it fill and the signal
/// rises, the envelope rises to each new peak at once.
#[derive(Debug, Clone)]
pub struct Agc {
    envelope: f32,
    /// Samples left of the start, in which the envelope rises at once.
    starting: u32,
    start_samples: u32,
    attack: f32,
    release: f32,
    target: f32,
    max_gain: f32,
}

impl Agc {
    const ATTACK_S: f32 = 0.002;
    const RELEASE_S: f32 = 0.5;
    /// As long as the longest channel filter takes to fill, since the
    /// signal rises for that long after a start.
    const START_S: f32 = 0.1;
    /// Output envelope level: -10 dBFS.
    const TARGET: f32 = 0.316;
    /// 80 dB.
    const MAX_GAIN: f32 = 10_000.0;

    pub fn new(sample_rate: f32) -> Self {
        let coefficient = |seconds: f32| 1.0 - (-1.0 / (seconds * sample_rate)).exp();
        let start_samples = (Self::START_S * sample_rate).ceil() as u32;
        Agc {
            envelope: 0.0,
            starting: start_samples,
            start_samples,
            attack: coefficient(Self::ATTACK_S),
            release: coefficient(Self::RELEASE_S),
            target: Self::TARGET,
            max_gain: Self::MAX_GAIN,
        }
    }

    pub fn process(&mut self, buf: &mut [f32]) {
        let floor = self.target / self.max_gain;
        for x in buf.iter_mut() {
            let level = x.abs();
            if self.starting > 0 && level > self.envelope {
                self.envelope = level;
            } else {
                let rate = if level > self.envelope {
                    self.attack
                } else {
                    self.release
                };
                self.envelope += (level - self.envelope) * rate;
            }
            self.starting = self.starting.saturating_sub(1);
            let gain = self.target / self.envelope.max(floor);
            // The attack takes a few samples; never hand out an overload.
            *x = (*x * gain).clamp(-1.0, 1.0);
        }
    }

    /// The gain currently applied, in dB.
    pub fn gain_db(&self) -> f32 {
        20.0 * (self.target / self.envelope.max(self.target / self.max_gain)).log10()
    }

    pub fn reset(&mut self) {
        self.envelope = 0.0;
        self.starting = self.start_samples;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f32 = 12_000.0;

    fn sine(amplitude: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| amplitude * (std::f32::consts::TAU * 1000.0 * i as f32 / RATE).sin())
            .collect()
    }

    fn settled_peak(amplitude: f32) -> f32 {
        let mut agc = Agc::new(RATE);
        let mut buf = sine(amplitude, 24_000);
        agc.process(&mut buf);
        buf[18_000..]
            .iter()
            .fold(0.0f32, |peak, x| peak.max(x.abs()))
    }

    #[test]
    fn weak_and_strong_signals_come_out_alike() {
        let weak = settled_peak(0.0005);
        let strong = settled_peak(0.5);
        for peak in [weak, strong] {
            // The envelope of a sine sits a little under its peak.
            assert!((0.3..0.5).contains(&peak), "settled at a peak of {peak}");
        }
        assert!((weak / strong - 1.0).abs() < 0.05);
    }

    #[test]
    fn gain_is_limited() {
        // Far below what 80 dB of gain can lift to the target.
        let peak = settled_peak(1e-7);
        assert!((peak - 1e-3).abs() < 1e-4, "peak {peak}");

        let mut agc = Agc::new(RATE);
        let mut silence = vec![0.0; 1000];
        agc.process(&mut silence);
        assert!(silence.iter().all(|x| *x == 0.0));
        assert!((agc.gain_db() - 80.0).abs() < 0.01);
    }

    #[test]
    fn a_start_is_not_loud() {
        // A signal already there when the gain control starts, as after a
        // change of mode: no louder at the start than once settled, from
        // the first sample on.
        for amplitude in [0.0005, 0.02, 0.9] {
            let mut agc = Agc::new(RATE);
            let mut buf = sine(amplitude, 1200);
            agc.process(&mut buf);
            let peak = buf.iter().fold(0.0f32, |peak, x| peak.max(x.abs()));
            assert!(peak < 0.5, "started at a peak of {peak}");

            // And the same again after a reset.
            agc.reset();
            let mut buf = sine(amplitude, 1200);
            agc.process(&mut buf);
            let peak = buf.iter().fold(0.0f32, |peak, x| peak.max(x.abs()));
            assert!(peak < 0.5, "restarted at a peak of {peak}");
        }
    }

    #[test]
    fn a_sudden_loud_signal_is_caught_without_overload() {
        let mut agc = Agc::new(RATE);
        let mut buf = sine(0.0005, 12_000);
        buf.extend(sine(0.9, 12_000));
        agc.process(&mut buf);
        assert!(buf.iter().all(|x| x.abs() <= 1.0));
        // 50 ms after the jump the level is back at the target.
        let after = buf[12_600..13_200]
            .iter()
            .fold(0.0f32, |peak, x| peak.max(x.abs()));
        assert!((0.3..0.5).contains(&after), "peak {after} after the jump");
    }
}
