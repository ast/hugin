use crate::SourceEvent;
use hugin_buf::BufferMut;
use num_complex::Complex32;

/// A pooled block for a backend to fill with samples.
pub type IqBlockMut = BufferMut<Complex32>;

/// Where a streaming receiver delivers its samples.
///
/// Called from the backend's own thread (a USB callback thread, a reader
/// loop). In real-time operation no method blocks. Samples are complex
/// baseband normalised to ±1.0.
pub trait IqSink: Send {
    /// A block to fill, of at least `block_len()` samples. `None` means the
    /// engine cannot keep up: the backend must discard the samples it meant
    /// to deliver and report them with `lost`.
    fn acquire(&mut self) -> Option<IqBlockMut>;

    /// Hands over a block whose first `len` samples are valid.
    fn submit(&mut self, block: IqBlockMut, len: usize);

    /// Reports samples that were dropped before reaching the sink, in the
    /// device or because `acquire` returned `None`.
    fn lost(&mut self, samples: u64);

    fn event(&mut self, event: SourceEvent);

    /// Capacity of the blocks `acquire` returns.
    fn block_len(&self) -> usize;

    /// For backends that receive samples in a buffer they do not own: copies
    /// them into pooled blocks. `lost_before` is the number of samples the
    /// device dropped ahead of this buffer.
    fn push(&mut self, samples: &[Complex32], lost_before: u64) {
        if lost_before > 0 {
            self.lost(lost_before);
        }
        for chunk in samples.chunks(self.block_len()) {
            match self.acquire() {
                Some(mut block) => {
                    block[..chunk.len()].copy_from_slice(chunk);
                    self.submit(block, chunk.len());
                }
                None => self.lost(chunk.len() as u64),
            }
        }
    }
}
