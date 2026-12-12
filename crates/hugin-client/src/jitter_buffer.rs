use std::collections::VecDeque;

/// Smooths out the uneven arrival of audio from the network before it goes
/// to the sound card.
///
/// Playback starts once a cushion of audio has built up. If the buffer runs
/// dry, silence is played until the cushion is back; if it grows too long,
/// because the sound card runs a little slower than the receiver's clock or
/// the network delivered a burst, the oldest audio is dropped.
#[derive(Debug, Clone)]
pub struct JitterBuffer {
    queue: VecDeque<f32>,
    /// Samples to gather before playback starts.
    target: usize,
    /// Samples beyond which the oldest are dropped.
    limit: usize,
    playing: bool,
    underruns: u64,
    overflows: u64,
}

impl JitterBuffer {
    const TARGET_S: f64 = 0.12;
    const LIMIT_S: f64 = 0.4;

    pub fn new(sample_rate: u32) -> JitterBuffer {
        let samples = |seconds: f64| (seconds * sample_rate as f64) as usize;
        JitterBuffer {
            queue: VecDeque::with_capacity(samples(Self::LIMIT_S) + samples(Self::TARGET_S)),
            target: samples(Self::TARGET_S),
            limit: samples(Self::LIMIT_S),
            playing: false,
            underruns: 0,
            overflows: 0,
        }
    }

    /// Adds audio that arrived from the network.
    pub fn push(&mut self, samples: &[f32]) {
        self.queue.extend(samples);
        if self.queue.len() > self.limit {
            // Back to the normal delay in one step.
            let surplus = self.queue.len() - self.target;
            self.queue.drain(..surplus);
            self.overflows += 1;
        }
        if self.queue.len() >= self.target {
            self.playing = true;
        }
    }

    /// Fills `out` for the sound card, with silence where there is no audio.
    pub fn pop(&mut self, out: &mut [f32]) {
        if !self.playing {
            out.fill(0.0);
            return;
        }
        let available = self.queue.len().min(out.len());
        for (slot, sample) in out.iter_mut().zip(self.queue.drain(..available)) {
            *slot = sample;
        }
        if available < out.len() {
            out[available..].fill(0.0);
            self.playing = false;
            self.underruns += 1;
        }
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

    fn ramp(start: usize, len: usize) -> Vec<f32> {
        (start..start + len).map(|i| i as f32).collect()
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

        // 120 ms is 5760 samples.
        buffer.push(&ramp(960, 4800));
        buffer.pop(&mut out);
        assert_eq!(out[..3], [0.0, 1.0, 2.0]);
        assert_eq!(out[479], 479.0);
        assert_eq!(buffer.underruns(), 0);
    }

    #[test]
    fn plays_in_order_across_pushes() {
        let mut buffer = JitterBuffer::new(RATE);
        buffer.push(&ramp(0, 5760));
        let mut played = Vec::new();
        for packet in 0..20 {
            buffer.push(&ramp(5760 + packet * 960, 960));
            let mut out = [0.0f32; 960];
            buffer.pop(&mut out);
            played.extend_from_slice(&out);
        }
        assert_eq!(played, ramp(0, 19_200));
    }

    #[test]
    fn running_dry_plays_silence_and_rebuffers() {
        let mut buffer = JitterBuffer::new(RATE);
        buffer.push(&ramp(1, 5760));
        let mut out = vec![0.0f32; 6000];
        buffer.pop(&mut out);
        assert_eq!(out[5759], 5760.0);
        assert!(out[5760..].iter().all(|&x| x == 0.0));
        assert_eq!(buffer.underruns(), 1);

        // A single packet is not enough to start again.
        buffer.push(&ramp(1, 960));
        buffer.pop(&mut out[..100]);
        assert!(out[..100].iter().all(|&x| x == 0.0));
        assert_eq!(buffer.underruns(), 1);
    }

    #[test]
    fn a_backlog_is_cut_to_the_normal_delay() {
        let mut buffer = JitterBuffer::new(RATE);
        // 500 ms at once.
        buffer.push(&ramp(0, 24_000));
        assert_eq!(buffer.len(), 5760);
        assert_eq!(buffer.overflows(), 1);

        // The newest audio is what was kept.
        let mut out = [0.0f32; 1];
        buffer.pop(&mut out);
        assert_eq!(out[0], (24_000 - 5760) as f32);
    }
}
