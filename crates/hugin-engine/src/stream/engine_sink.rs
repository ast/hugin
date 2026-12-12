use super::{FanOut, FlowMode, FrameFlags, IqFrame, SourceState};
use crossbeam_channel::Sender;
use hugin_device::{IqBlockMut, IqSink, SourceEvent};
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
        self.seq += samples;
        self.gap = true;
        self.state.add_lost(samples);
    }

    fn event(&mut self, event: SourceEvent) {
        let _ = self.events.send(event);
    }

    fn block_len(&self) -> usize {
        self.fan_out.pool().buffer_len()
    }
}
