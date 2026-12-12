use crate::DelayLine;

/// FIR delay line that always exposes its contents as one contiguous slice.
///
/// Every sample is written twice, `capacity` apart, so that the most recent
/// `taps` samples are contiguous wherever the write index is. This is the
/// in-process equivalent of a double-mapped buffer, without a file descriptor
/// and two memory mappings per filter.
#[derive(Debug, Clone)]
pub struct RingBuffer<T> {
    buffer: Vec<T>,  // 2 * capacity elements
    capacity: usize, // power of two, at least `taps`
    taps: usize,     // length of the delay
    write: usize,    // current write index
}

impl<T: Copy + Default> RingBuffer<T> {
    pub fn new(taps: usize) -> Self {
        let capacity = taps.next_power_of_two();
        RingBuffer {
            buffer: vec![T::default(); capacity * 2],
            capacity,
            taps,
            write: 0,
        }
    }

    #[inline]
    fn mask(&self, i: usize) -> usize {
        i & (self.capacity - 1)
    }

    /// Index of the oldest sample (`taps` positions behind the write index).
    #[inline]
    pub fn start(&self) -> usize {
        self.mask(self.write.wrapping_sub(self.taps))
    }

    /// Forgets all history.
    pub fn clear(&mut self) {
        self.buffer.fill(T::default());
        self.write = 0;
    }
}

impl<T: Copy + Default> DelayLine<T> for RingBuffer<T> {
    #[inline]
    fn push(&mut self, input: T) {
        let masked = self.mask(self.write);
        self.buffer[masked] = input;
        self.buffer[masked + self.capacity] = input;
        self.write = self.write.wrapping_add(1);
    }

    #[inline(always)]
    fn as_slice(&self) -> &[T] {
        let start = self.start();
        &self.buffer[start..start + self.taps]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use num_complex::Complex32;

    #[test]
    fn test_ringbuffer() {
        let taps = 7;
        let mut ringbuffer = RingBuffer::<u8>::new(taps);

        // should have 7 taps zeros
        assert_eq!(ringbuffer.as_slice(), &[0, 0, 0, 0, 0, 0, 0]);

        for _j in 0..(32768 * 8) {
            for i in 0..taps {
                ringbuffer.push(i as u8);
            }
            assert_eq!(ringbuffer.as_slice(), &[0, 1, 2, 3, 4, 5, 6]);
        }
    }

    #[test]
    fn test_ringbuffer_c32() {
        let taps = 32;
        let mut ringbuffer = RingBuffer::<Complex32>::new(taps);

        assert_eq!(ringbuffer.as_slice(), &[Complex32::new(0.0, 0.0); 32]);

        for _j in 0..(32768 * 8) {
            for i in 0..taps {
                ringbuffer.push(Complex32::new(i as f32, 0.0));
            }
        }

        let expected: Vec<Complex32> = (0..taps).map(|i| Complex32::new(i as f32, 0.0)).collect();
        assert_eq!(ringbuffer.as_slice(), expected.as_slice());
    }

    #[test]
    fn oldest_sample_comes_first() {
        let mut ringbuffer = RingBuffer::<u32>::new(3);
        for i in 1..=10 {
            ringbuffer.push(i);
        }
        assert_eq!(ringbuffer.as_slice(), &[8, 9, 10]);
        ringbuffer.clear();
        assert_eq!(ringbuffer.as_slice(), &[0, 0, 0]);
    }
}
