use hugin_buf::{Doublemap, DoublemapError};
use num_complex::Complex32;

/// Cuts a stream of samples into overlapping windows for the FFT.
///
/// Samples go into a ring buffer. Every time `hop` new samples have arrived,
/// the most recent `size` samples are handed out as one window. With `hop`
/// smaller than `size`, consecutive windows overlap by `size - hop` samples:
/// the history left in the ring. Only samples are counted, never time, so
/// the result does not depend on how fast or in what block sizes the samples
/// arrive.
pub(crate) struct Windower {
    /// Double-mapped, so that the last `size` samples are contiguous in
    /// memory wherever the write index is.
    ring: Doublemap<Complex32>,
    size: usize,
    hop: usize,
    /// Where the next sample is written.
    write: usize,
    /// Samples still to arrive before the next window is complete.
    until_window: usize,
    /// Stream index of the next sample.
    position: u64,
}

impl Windower {
    /// Windows of `size` samples, `hop` samples apart.
    pub(crate) fn new(size: usize, hop: usize) -> Result<Windower, DoublemapError> {
        assert!(size > 0 && hop > 0, "window size and hop must be positive");
        Ok(Windower {
            ring: Doublemap::new(size)?,
            size,
            hop,
            write: 0,
            until_window: size,
            position: 0,
        })
    }

    /// Forgets all history. The next window is complete once `size` samples
    /// have arrived, the first of which has stream index `position`.
    pub(crate) fn restart(&mut self, position: u64) {
        self.until_window = self.size;
        self.position = position;
    }

    /// Stream index of the next sample expected.
    pub(crate) fn position(&self) -> u64 {
        self.position
    }

    /// Adds samples that directly follow the ones before. Calls `on_window`
    /// with the stream index of a window's first sample and the window, for
    /// every window these samples complete.
    pub(crate) fn push(
        &mut self,
        mut samples: &[Complex32],
        mut on_window: impl FnMut(u64, &[Complex32]),
    ) {
        let capacity = self.ring.capacity();
        while !samples.is_empty() {
            // Up to the end of the next window, and no more than fits.
            let count = samples.len().min(self.until_window).min(capacity);
            let (now, later) = samples.split_at(count);
            self.ring.window_mut(self.write, count).copy_from_slice(now);
            self.write = (self.write + count) % capacity;
            self.position += count as u64;
            self.until_window -= count;
            samples = later;

            if self.until_window == 0 {
                let start = (self.write + capacity - self.size) % capacity;
                on_window(
                    self.position - self.size as u64,
                    self.ring.window(start, self.size),
                );
                self.until_window = self.hop;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Samples whose value is their stream index.
    fn ramp(from: u64, len: usize) -> Vec<Complex32> {
        (from..from + len as u64)
            .map(|i| Complex32::new(i as f32, 0.0))
            .collect()
    }

    /// Feeds `total` samples in blocks of `block` and returns the windows.
    fn windows(size: usize, hop: usize, block: usize, total: usize) -> Vec<(u64, Vec<Complex32>)> {
        let mut windower = Windower::new(size, hop).unwrap();
        let mut out = Vec::new();
        for chunk in ramp(0, total).chunks(block) {
            windower.push(chunk, |start, window| out.push((start, window.to_vec())));
        }
        assert_eq!(windower.position(), total as u64);
        out
    }

    #[test]
    fn windows_are_hop_samples_apart_and_hold_the_latest_history() {
        // 75 % overlap, blocks that divide neither the size nor the hop.
        let out = windows(1000, 250, 96, 5000);
        let starts: Vec<u64> = out.iter().map(|(start, _)| *start).collect();
        assert_eq!(starts, (0..=4000).step_by(250).collect::<Vec<u64>>());
        for (start, window) in &out {
            assert_eq!(window, &ramp(*start, 1000), "window at {start}");
        }
    }

    #[test]
    fn block_size_does_not_change_the_windows() {
        let reference = windows(4096, 1500, 4096, 40_000);
        assert_eq!(reference.len(), (40_000 - 4096) / 1500 + 1);
        for block in [1, 7, 1499, 1500, 10_000, 40_000] {
            assert_eq!(
                windows(4096, 1500, block, 40_000),
                reference,
                "block size {block}"
            );
        }
    }

    #[test]
    fn hop_longer_than_the_window_skips_samples() {
        let out = windows(100, 350, 64, 2000);
        let starts: Vec<u64> = out.iter().map(|(start, _)| *start).collect();
        assert_eq!(starts, vec![0, 350, 700, 1050, 1400, 1750]);
        assert_eq!(out[3].1, ramp(1050, 100));
    }

    #[test]
    fn many_wraps_of_a_large_ring() {
        // Larger than a page, so the ring's capacity equals the size.
        let size = 1 << 15;
        let out = windows(size, size / 8, 4096, size * 6);
        assert_eq!(out.len(), 41);
        let (start, last) = out.last().unwrap();
        assert_eq!(*start, (size * 5) as u64);
        assert_eq!(last, &ramp(*start, size));
    }

    #[test]
    fn restart_drops_history() {
        let mut windower = Windower::new(1000, 250).unwrap();
        let mut out = Vec::new();
        windower.push(&ramp(0, 1100), |start, window| {
            out.push((start, window.to_vec()))
        });
        assert_eq!(out.len(), 1);

        // A gap: the stream resumes at sample 5000.
        windower.restart(5000);
        windower.push(&ramp(5000, 999), |start, window| {
            out.push((start, window.to_vec()))
        });
        assert_eq!(out.len(), 1, "a window may not span the gap");
        windower.push(&ramp(5999, 251), |start, window| {
            out.push((start, window.to_vec()))
        });
        assert_eq!(out.len(), 3);
        assert_eq!(out[1], (5000, ramp(5000, 1000)));
        assert_eq!(out[2].0, 5250);
    }
}
