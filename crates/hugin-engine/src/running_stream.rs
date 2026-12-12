use crate::spectrum_worker::SpectrumWorker;
use crate::stream::{FanOut, SourceState};
use crossbeam_channel::Receiver;
use hugin_device::SourceEvent;
use std::sync::Arc;

/// Everything that exists only while the receiver is streaming.
pub(crate) struct RunningStream {
    pub(crate) fan_out: Arc<FanOut>,
    pub(crate) state: Arc<SourceState>,
    /// What the receiver backend reports besides samples.
    pub(crate) events: Receiver<SourceEvent>,
    pub(crate) spectrum: SpectrumWorker,
}
