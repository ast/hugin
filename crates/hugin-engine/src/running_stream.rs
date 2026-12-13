use crate::spectrum_worker::SpectrumWorker;
use crate::stream::{FanOut, FlowMode, SourceState};
use crossbeam_channel::Receiver;
use hugin_device::SourceEvent;
use std::sync::Arc;
use std::time::Instant;

/// Everything that exists only while the receiver is streaming.
pub(crate) struct RunningStream {
    pub(crate) fan_out: Arc<FanOut>,
    pub(crate) state: Arc<SourceState>,
    /// What the receiver backend reports besides samples.
    pub(crate) events: Receiver<SourceEvent>,
    pub(crate) spectrum: SpectrumWorker,
    pub(crate) flow: FlowMode,
    /// Samples delivered and lost when the watchdog last saw them move, and
    /// when that was.
    pub(crate) seen_samples: u64,
    pub(crate) seen_at: Instant,
}
