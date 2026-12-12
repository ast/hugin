use super::FrameFlags;
use hugin_buf::Shared;
use hugin_types::StreamTime;
use num_complex::Complex32;
use std::fmt;

/// A block of wideband IQ with everything needed to interpret it.
///
/// Frames describe themselves, so a consumer never needs to ask what the
/// receiver was tuned to when the samples were taken.
pub struct IqFrame {
    /// Index of the first sample since the stream started, counting samples
    /// that were lost. A consumer that sees `seq` jump has missed frames.
    pub seq: u64,
    /// Incremented every time the receiver is retuned.
    pub epoch: u32,
    pub center_hz: f64,
    pub sample_rate: f64,
    pub flags: FrameFlags,
    len: usize,
    data: Shared<Complex32>,
}

impl IqFrame {
    pub(crate) fn new(
        seq: u64,
        epoch: u32,
        center_hz: f64,
        sample_rate: f64,
        flags: FrameFlags,
        len: usize,
        data: Shared<Complex32>,
    ) -> Self {
        assert!(len <= data.len());
        IqFrame {
            seq,
            epoch,
            center_hz,
            sample_rate,
            flags,
            len,
            data,
        }
    }

    pub fn samples(&self) -> &[Complex32] {
        &self.data[..self.len]
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The `seq` of the frame that follows this one without a gap.
    pub fn end_seq(&self) -> u64 {
        self.seq + self.len as u64
    }

    /// Stream time of the first sample.
    pub fn time(&self) -> StreamTime {
        StreamTime::from_samples(self.seq, self.sample_rate)
    }
}

impl fmt::Debug for IqFrame {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IqFrame")
            .field("seq", &self.seq)
            .field("epoch", &self.epoch)
            .field("center_hz", &self.center_hz)
            .field("sample_rate", &self.sample_rate)
            .field("flags", &self.flags)
            .field("len", &self.len)
            .finish()
    }
}
