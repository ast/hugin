use std::collections::VecDeque;

/// Smooths out the uneven arrival of audio from the network before it goes
/// to the sound card, and keeps the two clocks together.
///
/// Playback starts once a cushion of audio has built up. The sound card's
/// clock is never quite the receiver's, so the cushion slowly grows or
/// shrinks; when it has moved far enough from where it should be, the audio
/// is played a little faster or slower, too little to hear, until it is
/// back. Only when that is not enough, after a burst from the network or a
/// stall, is audio dropped or silence played, and then with a fade rather
/// than a click.
#[derive(Debug, Clone)]
pub struct JitterBuffer {
    queue: VecDeque<f32>,
    sample_rate: f32,
    /// Samples to gather before playback starts, and to keep queued.
    target: usize,
    /// Samples beyond which the oldest are dropped.
    limit: usize,
    /// How far the cushion may be from `target` before it is steered back.
    band: f32,
    /// Samples of a fade.
    fade: usize,
    playing: bool,
    /// The cushion over the last second or so, in samples.
    level: f32,
    /// How much faster than the sound card asks the queue is read: zero,
    /// or `STEER` one way or the other.
    steer: f32,
    /// How far the next output sample lies between the first two queued.
    frac: f32,
    /// Output samples left of the fade that starts playback.
    fading_in: usize,
    underruns: u64,
    overflows: u64,
}

impl JitterBuffer {
    const TARGET_S: f64 = 0.12;
    const LIMIT_S: f64 = 0.4;
    const BAND_S: f64 = 0.04;
    const FADE_S: f64 = 0.005;
    /// Half a percent: a twelfth of a semitone, and forty times what
    /// sound cards are usually off by.
    const STEER: f32 = 0.005;

    pub fn new(sample_rate: u32) -> JitterBuffer {
        let samples = |seconds: f64| (seconds * sample_rate as f64) as usize;
        JitterBuffer {
            // Room for the largest cushion there may be, so that nothing
            // is allocated where the sound card is served.
            queue: VecDeque::with_capacity(2 * samples(Self::LIMIT_S) + samples(Self::TARGET_S)),
            sample_rate: sample_rate as f32,
            target: samples(Self::TARGET_S),
            limit: samples(Self::LIMIT_S),
            band: samples(Self::BAND_S) as f32,
            fade: samples(Self::FADE_S).max(1),
            playing: false,
            level: 0.0,
            steer: 0.0,
            frac: 0.0,
            fading_in: 0,
            underruns: 0,
            overflows: 0,
        }
    }

    /// Sets how much is kept in hand before playing, in milliseconds,
    /// within `JitterMeter::CUSHION_MS`. What is queued is not touched:
    /// playback drifts to the new delay as it corrects any other.
    pub fn set_target_ms(&mut self, ms: u32) {
        let bounds = crate::JitterMeter::CUSHION_MS;
        let ms = ms.clamp(*bounds.start(), *bounds.end());
        let headroom = self.limit - self.target;
        self.target = (ms as f32 * self.sample_rate / 1000.0) as usize;
        self.limit = self.target + headroom;
    }

    pub fn target_ms(&self) -> u32 {
        (self.target as f32 * 1000.0 / self.sample_rate).round() as u32
    }

    /// Adds audio that arrived from the network.
    pub fn push(&mut self, samples: &[f32]) {
        self.queue.extend(samples);
        if self.queue.len() > self.limit {
            // Back to the normal delay in one step, sliding from the audio
            // that is skipped into the audio that is kept.
            let surplus = self.queue.len() - self.target;
            for i in 0..self.fade {
                let weight = (i + 1) as f32 / (self.fade + 1) as f32;
                self.queue[surplus + i] =
                    self.queue[i] * (1.0 - weight) + self.queue[surplus + i] * weight;
            }
            self.queue.drain(..surplus);
            self.level = self.queue.len() as f32;
            self.steer = 0.0;
            self.overflows += 1;
        }
        if !self.playing && self.queue.len() >= self.target {
            self.playing = true;
            self.level = self.queue.len() as f32;
            self.steer = 0.0;
            self.frac = 0.0;
            self.fading_in = self.fade;
        }
    }

    /// Fills `out` for the sound card, with silence where there is no audio.
    pub fn pop(&mut self, out: &mut [f32]) {
        if !self.playing {
            out.fill(0.0);
            return;
        }
        self.steer(out.len());
        let filled = if self.steer == 0.0 && self.frac == 0.0 {
            self.copy(out)
        } else {
            self.resample(out)
        };

        let fading = self.fading_in.min(filled);
        for slot in &mut out[..fading] {
            *slot *= (self.fade - self.fading_in + 1) as f32 / (self.fade + 1) as f32;
            self.fading_in -= 1;
        }
        if filled < out.len() {
            // Ran dry: the last of the audio fades away, and playback
            // waits for the cushion to build up again.
            let tail = self.fade.min(filled);
            for (i, slot) in out[filled - tail..filled].iter_mut().enumerate() {
                *slot *= (tail - i) as f32 / (tail + 1) as f32;
            }
            out[filled..].fill(0.0);
            self.queue.clear();
            self.playing = false;
            self.underruns += 1;
        }
    }

    /// Decides whether to play faster, slower or as asked, from how the
    /// cushion has been over the last second.
    fn steer(&mut self, asked: usize) {
        let weight = (asked as f32 / self.sample_rate).min(1.0);
        self.level += (self.queue.len() as f32 - self.level) * weight;
        let surplus = self.level - self.target as f32;
        if self.steer == 0.0 {
            if surplus.abs() > self.band {
                self.steer = Self::STEER.copysign(surplus);
            }
        } else if surplus * self.steer <= 0.0 {
            // Back where it should be.
            self.steer = 0.0;
        }
    }

    /// Hands out queued samples as they are. Returns how many there were.
    fn copy(&mut self, out: &mut [f32]) -> usize {
        let count = self.queue.len().min(out.len());
        for (slot, sample) in out.iter_mut().zip(self.queue.drain(..count)) {
            *slot = sample;
        }
        count
    }

    /// Hands out the queue read at a slightly different speed, each output
    /// sample between two queued ones. Returns how many could be made.
    fn resample(&mut self, out: &mut [f32]) -> usize {
        let step = 1.0 + self.steer;
        for (made, slot) in out.iter_mut().enumerate() {
            if self.queue.len() < 2 {
                return made;
            }
            let (a, b) = (self.queue[0], self.queue[1]);
            *slot = a + (b - a) * self.frac;
            self.frac += step;
            while self.frac >= 1.0 && !self.queue.is_empty() {
                self.queue.pop_front();
                self.frac -= 1.0;
            }
        }
        out.len()
    }

    /// Samples waiting to be played.
    pub fn len(&self) -> usize {
        self.queue.len()
    }

    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }

    /// Times playback ran out of audio.
    pub fn underruns(&self) -> u64 {
        self.underruns
    }

    /// Times audio was dropped because too much had queued up.
    pub fn overflows(&self) -> u64 {
        self.overflows
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;
    /// Samples of a fade at this rate: 5 ms.
    const FADE: usize = 240;
    /// 120 ms.
    const TARGET: usize = 5760;

    fn ramp(start: usize, len: usize) -> Vec<f32> {
        (start..start + len).map(|i| i as f32).collect()
    }

    fn tone(start: usize, len: usize) -> Vec<f32> {
        (start..start + len)
            .map(|i| (i as f64 * std::f64::consts::TAU * 440.0 / RATE as f64).sin() as f32)
            .collect()
    }

    /// The largest step from one sample to the next.
    fn steepest(audio: &[f32]) -> f32 {
        audio
            .windows(2)
            .map(|pair| (pair[1] - pair[0]).abs())
            .fold(0.0, f32::max)
    }

    #[test]
    fn waits_for_a_cushion_before_playing() {
        let mut buffer = JitterBuffer::new(RATE);
        let mut out = [1.0f32; 480];

        buffer.push(&ramp(0, 960));
        buffer.pop(&mut out);
        assert!(
            out.iter().all(|&x| x == 0.0),
            "played before the cushion was there"
        );
        assert_eq!(buffer.len(), 960);

        buffer.push(&ramp(960, 4800));
        buffer.pop(&mut out);
        // It comes in with a fade, and is then the audio as it was.
        assert!(out[1] > 0.0 && out[1] < 1.0);
        assert_eq!(out[FADE..FADE + 3], [240.0, 241.0, 242.0]);
        assert_eq!(out[479], 479.0);
        assert_eq!(buffer.underruns(), 0);
    }

    #[test]
    fn plays_in_order_across_pushes() {
        let mut buffer = JitterBuffer::new(RATE);
        buffer.push(&ramp(0, TARGET));
        let mut played = Vec::new();
        for packet in 0..20 {
            buffer.push(&ramp(TARGET + packet * 960, 960));
            let mut out = [0.0f32; 960];
            buffer.pop(&mut out);
            played.extend_from_slice(&out);
        }
        assert_eq!(played[FADE..], ramp(FADE, 19_200 - FADE));
    }

    #[test]
    fn running_dry_fades_out_and_rebuffers() {
        let mut buffer = JitterBuffer::new(RATE);
        buffer.push(&vec![1.0; TARGET]);
        let mut out = vec![0.0f32; 6000];
        buffer.pop(&mut out);
        assert_eq!(out[TARGET - FADE - 1], 1.0);
        // Down to nothing without a step.
        assert!(steepest(&out[FADE..]) < 0.01);
        assert!(out[TARGET..].iter().all(|&x| x == 0.0));
        assert_eq!(buffer.underruns(), 1);

        // A single packet is not enough to start again.
        buffer.push(&ramp(1, 960));
        buffer.pop(&mut out[..100]);
        assert!(out[..100].iter().all(|&x| x == 0.0));
        assert_eq!(buffer.underruns(), 1);
    }

    #[test]
    fn a_backlog_is_cut_to_the_normal_delay_without_a_click() {
        let mut buffer = JitterBuffer::new(RATE);
        buffer.push(&tone(0, TARGET));
        let mut out = vec![0.0f32; 960];
        buffer.pop(&mut out);
        let mut played = out.clone();
        // 500 ms at once.
        buffer.push(&tone(TARGET, 24_000));
        assert_eq!(buffer.len(), TARGET);
        assert_eq!(buffer.overflows(), 1);
        for _ in 0..4 {
            buffer.pop(&mut out);
            played.extend_from_slice(&out);
        }
        // A 440 Hz tone steps 0.058 a sample at most; a cut would step up
        // to 2.
        assert!(
            steepest(&played[FADE..]) < 0.1,
            "{}",
            steepest(&played[FADE..])
        );
        // The newest audio is what was kept.
        let kept = tone(TARGET + 24_000 - TARGET, TARGET);
        assert_eq!(played[960 + FADE..960 + FADE + 100], kept[FADE..FADE + 100]);
    }

    /// Plays for `seconds` with the network delivering `speed` times what
    /// the sound card takes. Returns what was played and the cushion at
    /// the end.
    fn drift(speed: f64, seconds: usize) -> (JitterBuffer, Vec<f32>) {
        let mut buffer = JitterBuffer::new(RATE);
        let (mut sent, mut owed) = (0usize, 0.0f64);
        let mut played = Vec::new();
        let mut out = [0.0f32; 480];
        // The sound card asks for 10 ms at a time.
        for _ in 0..seconds * 100 {
            owed += 480.0 * speed;
            while owed >= 960.0 {
                buffer.push(&tone(sent, 960));
                sent += 960;
                owed -= 960.0;
            }
            buffer.pop(&mut out);
            played.extend_from_slice(&out);
        }
        (buffer, played)
    }

    #[test]
    fn clocks_that_differ_are_followed_without_a_glitch() {
        // A third of a percent either way: more than any sound card, and
        // enough to fill or empty the buffer in a minute if left alone.
        for speed in [1.003, 0.997] {
            let (buffer, played) = drift(speed, 120);
            assert_eq!(
                (buffer.underruns(), buffer.overflows()),
                (0, 0),
                "at {speed}"
            );
            let cushion = buffer.len() as f32 / RATE as f32;
            assert!((0.06..0.2).contains(&cushion), "{cushion} s at {speed}");
            // The tone is whole throughout.
            let start = TARGET + FADE;
            assert!(steepest(&played[start..]) < 0.07, "at {speed}");
        }
    }

    #[test]
    fn clocks_that_agree_are_left_alone() {
        let (buffer, played) = drift(1.0, 20);
        assert_eq!((buffer.underruns(), buffer.overflows()), (0, 0));
        // Sample for sample what was sent, once it has faded in.
        let silent = played.iter().position(|&x| x != 0.0).unwrap() - 1;
        let sent = tone(0, played.len());
        assert_eq!(played[silent + FADE..], sent[FADE..played.len() - silent]);
    }

    #[test]
    fn a_larger_cushion_is_waited_for_before_playing() {
        let mut buffer = JitterBuffer::new(48_000);
        buffer.set_target_ms(200);
        let mut out = [1.0f32; 480];
        // 150 ms: enough for the usual cushion, not for this one.
        buffer.push(&vec![0.5; 7200]);
        buffer.pop(&mut out);
        assert!(out.iter().all(|&sample| sample == 0.0));
        buffer.push(&vec![0.5; 2400]);
        buffer.pop(&mut out);
        assert!(out.iter().any(|&sample| sample != 0.0));
        // And more than the old limit may then wait without being cut.
        buffer.push(&vec![0.5; 12_000]);
        assert_eq!(buffer.overflows(), 0);
    }

    #[test]
    fn the_cushion_is_kept_within_its_bounds() {
        let mut buffer = JitterBuffer::new(48_000);
        buffer.set_target_ms(5);
        assert_eq!(buffer.target_ms(), 120);
        buffer.set_target_ms(5000);
        assert_eq!(buffer.target_ms(), 400);
    }
}
