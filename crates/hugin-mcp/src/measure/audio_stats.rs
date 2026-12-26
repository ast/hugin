use super::goertzel::{to_db, tone_amplitude};

/// Samples in a block looked at for clicks: 20 ms at 48 kHz, one packet.
const BLOCK: usize = hugin_proto::AUDIO_PACKET_SAMPLES;

/// A step this many times steeper than the signal's usual steepest counts
/// as a click.
const CLICK_RATIO: f32 = 3.0;

/// Steps smaller than this are never clicks: they cannot be heard.
const CLICK_FLOOR: f32 = 0.003;

/// A sudden step in the audio, far steeper than the signal itself makes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Click {
    /// Time from the start of the audio, in seconds.
    pub at_s: f64,
    /// Size of the step between two neighbouring samples, full scale = 1.
    pub step: f32,
    /// How many times steeper than the signal's usual steepest step.
    pub ratio: f32,
}

/// What a stretch of audio is like.
#[derive(Debug, Clone, PartialEq)]
pub struct AudioStats {
    pub seconds: f64,
    pub rms_dbfs: f64,
    pub peak: f32,
    /// The mean: an offset from zero.
    pub dc: f64,
    /// The largest step between two neighbouring samples.
    pub steepest_step: f32,
    /// The steepest step of a usual 20 ms: what the signal itself makes.
    pub usual_step: f32,
    pub clicks: Vec<Click>,
    /// The level in dBFS of each tone asked about, with its frequency.
    pub tones: Vec<(f64, f64)>,
    /// Power of those tones together over the power of everything else, in
    /// dB: a signal-to-noise-and-distortion ratio if the tones are the
    /// signal. `None` if no tones were asked about.
    pub tones_to_rest_db: Option<f64>,
}

impl AudioStats {
    /// Measures `audio` sampled at `rate`, and in it the tones at `tones_hz`.
    pub fn of(audio: &[f32], rate: f64, tones_hz: &[f64]) -> AudioStats {
        let n = audio.len().max(1) as f64;
        let dc = audio.iter().map(|&x| x as f64).sum::<f64>() / n;
        let power = audio.iter().map(|&x| (x as f64).powi(2)).sum::<f64>() / n;
        let peak = audio.iter().fold(0.0f32, |peak, x| peak.max(x.abs()));

        // The steepest step in each block, and where.
        let steps: Vec<(f32, usize)> = (0..audio.len().saturating_sub(1))
            .step_by(BLOCK)
            .map(|start| {
                let end = (start + BLOCK).min(audio.len() - 1);
                (start..end).fold((0.0f32, start), |best, i| {
                    let step = (audio[i + 1] - audio[i]).abs();
                    if step > best.0 { (step, i + 1) } else { best }
                })
            })
            .collect();
        let steepest_step = steps.iter().fold(0.0f32, |steepest, s| steepest.max(s.0));
        // What nine blocks in ten stay under: the signal's own doing, also
        // when it comes and goes, like keyed Morse.
        let usual_step = {
            let mut sorted: Vec<f32> = steps.iter().map(|s| s.0).collect();
            sorted.sort_by(f32::total_cmp);
            let index = (sorted.len() * 9 / 10).min(sorted.len().saturating_sub(1));
            sorted.get(index).copied().unwrap_or(0.0)
        };
        let clicks = steps
            .iter()
            .filter(|(step, _)| *step > CLICK_FLOOR && *step > usual_step * CLICK_RATIO)
            .map(|&(step, at)| Click {
                at_s: at as f64 / rate,
                step,
                ratio: step / usual_step.max(1e-9),
            })
            .collect();

        let amplitudes: Vec<f64> = tones_hz
            .iter()
            .map(|&freq| tone_amplitude(audio, rate, freq))
            .collect();
        let tones_to_rest_db = (!tones_hz.is_empty()).then(|| {
            let tones: f64 = amplitudes.iter().map(|a| a * a / 2.0).sum();
            let rest = (power - dc * dc - tones).max(1e-15);
            10.0 * (tones.max(1e-15) / rest).log10()
        });

        AudioStats {
            seconds: audio.len() as f64 / rate,
            rms_dbfs: 10.0 * power.max(1e-24).log10(),
            peak,
            dc,
            steepest_step,
            usual_step,
            clicks,
            tones: tones_hz
                .iter()
                .zip(&amplitudes)
                .map(|(&freq, &amplitude)| (freq, to_db(amplitude)))
                .collect(),
            tones_to_rest_db,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    const RATE: f64 = 48_000.0;

    fn tones(parts: &[(f64, f64)], n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| {
                parts
                    .iter()
                    .map(|&(freq, amplitude)| amplitude * (TAU * freq * i as f64 / RATE).cos())
                    .sum::<f64>() as f32
            })
            .collect()
    }

    #[test]
    fn a_clean_signal_has_levels_and_no_clicks() {
        let audio = tones(&[(700.0, 0.2), (1900.0, 0.1)], 96_000);
        let stats = AudioStats::of(&audio, RATE, &[700.0, 1900.0, 1300.0]);
        assert_eq!(stats.seconds, 2.0);
        assert!((stats.tones[0].1 - to_db(0.2)).abs() < 0.01);
        assert!((stats.tones[1].1 - to_db(0.1)).abs() < 0.01);
        assert!(stats.tones[2].1 < -90.0);
        // Power of both tones: (0.04 + 0.01) / 2.
        assert!((stats.rms_dbfs - 10.0 * 0.025f64.log10()).abs() < 0.01);
        assert!((stats.peak - 0.3).abs() < 0.001);
        assert!(stats.dc.abs() < 1e-6);
        assert!(stats.clicks.is_empty(), "{:?}", stats.clicks);
        // Nothing but the tones is there.
        assert!(stats.tones_to_rest_db.unwrap() > 60.0);
    }

    #[test]
    fn a_step_is_found_as_a_click() {
        let mut audio = tones(&[(1000.0, 0.3)], 96_000);
        // Half a second of silence cut in, as when a filter restarts.
        for sample in &mut audio[60_000..60_480] {
            *sample = 0.0;
        }
        // Where the cut begins and ends the signal is not near zero.
        assert!(audio[59_999].abs() > 0.1 && audio[60_480].abs() > 0.1);
        let stats = AudioStats::of(&audio, RATE, &[1000.0]);
        assert!(!stats.clicks.is_empty());
        let first = stats.clicks[0];
        assert!((first.at_s - 1.25).abs() < 0.02, "at {}", first.at_s);
        assert!(first.ratio > 3.0);
        assert_eq!(
            stats.steepest_step,
            stats.clicks.iter().fold(0.0, |m, c| c.step.max(m))
        );
    }

    #[test]
    fn keying_is_not_clicking() {
        // A tone switched on and off with soft edges, on less than half
        // the time.
        let audio: Vec<f32> = tones(&[(700.0, 0.3)], 96_000)
            .into_iter()
            .enumerate()
            .map(|(i, x)| {
                let phase = (i % 9600) as f32;
                let key = (phase / 240.0).min(1.0) * ((3600.0 - phase) / 240.0).clamp(0.0, 1.0);
                x * key
            })
            .collect();
        let stats = AudioStats::of(&audio, RATE, &[]);
        assert!(stats.clicks.is_empty(), "{:?}", stats.clicks);
        assert_eq!(stats.tones_to_rest_db, None);
    }

    #[test]
    fn noise_and_distortion_lower_the_ratio() {
        // A tone with a harmonic 40 dB down.
        let audio = tones(&[(1000.0, 0.3), (2000.0, 0.003)], 96_000);
        let stats = AudioStats::of(&audio, RATE, &[1000.0]);
        assert!((stats.tones_to_rest_db.unwrap() - 40.0).abs() < 0.5);
    }

    #[test]
    fn silence_and_nothing_are_measured_too() {
        let stats = AudioStats::of(&[0.0; 4800], RATE, &[1000.0]);
        assert!(stats.rms_dbfs < -200.0);
        assert!(stats.clicks.is_empty());
        let nothing = AudioStats::of(&[], RATE, &[]);
        assert_eq!(nothing.seconds, 0.0);
        assert_eq!(nothing.steepest_step, 0.0);
    }
}
