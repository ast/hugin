use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

/// A queue of samples from one thread to another that neither ever waits
/// on: what the network thread hands the sound card's callback, which must
/// not be held up by a lock the other side has.
///
/// One thread may push and one may pop. More of either would not be unsafe,
/// only garble the audio.
pub struct SampleRing {
    /// Samples as the bits of an `f32`.
    slots: Box<[AtomicU32]>,
    /// Samples popped in all; only the popping side changes it.
    head: AtomicUsize,
    /// Samples pushed in all; only the pushing side changes it.
    tail: AtomicUsize,
}

impl SampleRing {
    /// A ring for at least `capacity` samples.
    pub fn new(capacity: usize) -> SampleRing {
        let slots = (0..capacity.next_power_of_two().max(2))
            .map(|_| AtomicU32::new(0))
            .collect();
        SampleRing {
            slots,
            head: AtomicUsize::new(0),
            tail: AtomicUsize::new(0),
        }
    }

    fn mask(&self) -> usize {
        self.slots.len() - 1
    }

    /// Adds as many of `samples` as there is room for, from the first on,
    /// and returns how many that was.
    pub fn push(&self, samples: &[f32]) -> usize {
        let tail = self.tail.load(Ordering::Relaxed);
        let queued = tail.wrapping_sub(self.head.load(Ordering::Acquire));
        let count = samples.len().min(self.slots.len() - queued);
        for (i, sample) in samples[..count].iter().enumerate() {
            self.slots[tail.wrapping_add(i) & self.mask()]
                .store(sample.to_bits(), Ordering::Relaxed);
        }
        self.tail.store(tail.wrapping_add(count), Ordering::Release);
        count
    }

    /// Takes the oldest samples into `out`, as many as there are and fit,
    /// and returns how many that was.
    pub fn pop(&self, out: &mut [f32]) -> usize {
        let head = self.head.load(Ordering::Relaxed);
        let queued = self.tail.load(Ordering::Acquire).wrapping_sub(head);
        let count = out.len().min(queued);
        for (i, slot) in out[..count].iter_mut().enumerate() {
            let bits = self.slots[head.wrapping_add(i) & self.mask()].load(Ordering::Relaxed);
            *slot = f32::from_bits(bits);
        }
        self.head.store(head.wrapping_add(count), Ordering::Release);
        count
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn what_goes_in_comes_out_in_order() {
        let ring = SampleRing::new(8);
        assert_eq!(ring.push(&[1.0, 2.0, 3.0]), 3);
        let mut out = [0.0; 2];
        assert_eq!(ring.pop(&mut out), 2);
        assert_eq!(out, [1.0, 2.0]);
        // Round the end of the ring.
        assert_eq!(ring.push(&[4.0, 5.0, 6.0, 7.0, 8.0, 9.0]), 6);
        let mut out = [0.0; 16];
        assert_eq!(ring.pop(&mut out), 7);
        assert_eq!(out[..7], [3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0]);
        assert_eq!(ring.pop(&mut out), 0);
    }

    #[test]
    fn a_full_ring_takes_no_more() {
        let ring = SampleRing::new(4);
        assert_eq!(ring.push(&[1.0; 6]), 4);
        assert_eq!(ring.push(&[2.0]), 0);
        let mut out = [0.0; 1];
        ring.pop(&mut out);
        assert_eq!(ring.push(&[2.0, 3.0]), 1);
    }

    #[test]
    fn two_threads_lose_and_reorder_nothing() {
        const COUNT: usize = 200_000;
        let ring = Arc::new(SampleRing::new(1024));
        let producer = std::thread::spawn({
            let ring = Arc::clone(&ring);
            move || {
                let samples: Vec<f32> = (0..COUNT).map(|i| i as f32).collect();
                let mut sent = 0;
                while sent < COUNT {
                    let end = (sent + 100).min(COUNT);
                    sent += ring.push(&samples[sent..end]);
                    std::thread::yield_now();
                }
            }
        });
        let mut next = 0;
        let mut out = [0.0f32; 77];
        while next < COUNT {
            let count = ring.pop(&mut out);
            for &sample in &out[..count] {
                assert_eq!(sample, next as f32);
                next += 1;
            }
        }
        producer.join().unwrap();
    }
}
