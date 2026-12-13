use super::{FanOut, FlowMode, FrameFlags, IqFrame, SourceState};
use crossbeam_channel::Sender;
use hugin_device::{IqBlockMut, IqSink, SourceEvent};
use num_complex::Complex32;
use std::sync::Arc;

/// The engine's `IqSink`: turns blocks from a receiver backend into stamped
/// frames and fans them out.
pub struct EngineSink {
    fan_out: Arc<FanOut>,
    state: Arc<SourceState>,
    flow: FlowMode,
    events: Sender<SourceEvent>,
    /// Index of the next sample.
    seq: u64,
    /// Epoch of the previous frame.
    epoch: u32,
    /// Samples were lost since the previous frame.
    gap: bool,
    /// A block that `push` has not yet filled, and how much of it is filled.
    partial: Option<(IqBlockMut, usize)>,
}

impl EngineSink {
    /// `events` receives what the backend reports besides samples.
    pub fn new(
        fan_out: Arc<FanOut>,
        state: Arc<SourceState>,
        flow: FlowMode,
        events: Sender<SourceEvent>,
    ) -> Self {
        let epoch = state.epoch();
        EngineSink {
            fan_out,
            state,
            flow,
            events,
            seq: 0,
            epoch,
            gap: false,
            partial: None,
        }
    }

    /// Sends what `push` has gathered so far, so that what follows it in
    /// the stream is numbered from the right sample.
    fn flush(&mut self) {
        if let Some((block, len)) = self.partial.take() {
            self.submit(block, len);
        }
    }
}

impl IqSink for EngineSink {
    fn acquire(&mut self) -> Option<IqBlockMut> {
        match self.flow {
            FlowMode::Realtime => self.fan_out.pool().try_get(),
            FlowMode::Lossless => Some(self.fan_out.pool().get()),
        }
    }

    fn submit(&mut self, block: IqBlockMut, len: usize) {
        let epoch = self.state.epoch();
        let mut flags = FrameFlags::NONE;
        if self.gap || epoch != self.epoch {
            flags = flags | FrameFlags::DISCONTINUITY;
        }
        self.gap = false;
        self.epoch = epoch;

        let frame = IqFrame::new(
            self.seq,
            epoch,
            self.state.center_hz(),
            self.state.sample_rate(),
            flags,
            len,
            block.freeze(),
        );
        self.seq += len as u64;
        self.state.add_delivered(len as u64);
        self.fan_out.send(Arc::new(frame), self.flow);
    }

    fn lost(&mut self, samples: u64) {
        self.flush();
        self.seq += samples;
        self.gap = true;
        self.state.add_lost(samples);
    }

    fn event(&mut self, event: SourceEvent) {
        self.flush();
        let _ = self.events.send(event);
    }

    fn block_len(&self) -> usize {
        self.fan_out.pool().buffer_len()
    }

    /// Gathers what the device delivers into full blocks, however short its
    /// transfers are: the queues downstream are counted in frames, and are
    /// only as long as they are meant to be if the frames are.
    fn push(&mut self, mut samples: &[Complex32], lost_before: u64) {
        if lost_before > 0 {
            self.lost(lost_before);
        }
        let block_len = self.block_len();
        while !samples.is_empty() {
            let (mut block, filled) = match self.partial.take() {
                Some(partial) => partial,
                None => match self.acquire() {
                    Some(block) => (block, 0),
                    None => {
                        self.lost(samples.len() as u64);
                        return;
                    }
                },
            };
            let take = samples.len().min(block_len - filled);
            block[filled..filled + take].copy_from_slice(&samples[..take]);
            samples = &samples[take..];
            if filled + take == block_len {
                self.submit(block, block_len);
            } else {
                self.partial = Some((block, filled + take));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp(from: usize, len: usize) -> Vec<Complex32> {
        (from..from + len)
            .map(|i| Complex32::new(i as f32, 0.0))
            .collect()
    }

    #[test]
    fn short_pushes_are_gathered_into_full_blocks() {
        let fan_out = FanOut::new(8);
        let tap = fan_out.add_tap(16);
        let state = Arc::new(SourceState::new(0.0, 48_000.0));
        let (events, _source_events) = crossbeam_channel::unbounded();
        let mut sink = EngineSink::new(Arc::clone(&fan_out), state, FlowMode::Realtime, events);

        // Five transfers of three samples: one full block, seven left over.
        for i in 0..5 {
            sink.push(&ramp(i * 3, 3), 0);
        }
        let first = tap.try_recv().unwrap();
        assert_eq!((first.seq, first.len()), (0, 8));
        assert_eq!(first.samples(), ramp(0, 8));
        assert!(tap.try_recv().is_err());

        // A loss sends what was gathered, so that the numbering holds.
        sink.push(&ramp(100, 8), 2);
        let second = tap.try_recv().unwrap();
        assert_eq!((second.seq, second.len()), (8, 7));
        assert_eq!(second.samples(), ramp(8, 7));
        assert!(!second.flags.contains(FrameFlags::DISCONTINUITY));
        let third = tap.try_recv().unwrap();
        assert_eq!((third.seq, third.len()), (17, 8));
        assert_eq!(third.samples(), ramp(100, 8));
        assert!(third.flags.contains(FrameFlags::DISCONTINUITY));
    }
}
