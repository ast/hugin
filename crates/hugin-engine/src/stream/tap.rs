use super::{FanOut, IqFrame};
use crossbeam_channel::{Receiver, RecvError, TryRecvError};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Weak};

/// One consumer's end of the fan-out. Dropping it detaches the consumer.
#[derive(Debug)]
pub struct Tap {
    pub(crate) id: u64,
    pub(crate) rx: Receiver<Arc<IqFrame>>,
    pub(crate) dropped: Arc<AtomicU64>,
    pub(crate) fan_out: Weak<FanOut>,
}

impl Tap {
    /// Waits for the next frame. An error means the stream has ended and
    /// every queued frame has been taken.
    pub fn recv(&self) -> Result<Arc<IqFrame>, RecvError> {
        self.rx.recv()
    }

    pub fn try_recv(&self) -> Result<Arc<IqFrame>, TryRecvError> {
        self.rx.try_recv()
    }

    /// The underlying queue, for waiting on frames and control messages
    /// together with `crossbeam_channel::select!`.
    pub fn receiver(&self) -> &Receiver<Arc<IqFrame>> {
        &self.rx
    }

    /// Samples this consumer missed because its queue was full.
    pub fn dropped_samples(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }
}

impl Drop for Tap {
    fn drop(&mut self) {
        if let Some(fan_out) = self.fan_out.upgrade() {
            fan_out.remove_tap(self.id);
        }
    }
}
