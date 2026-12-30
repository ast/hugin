use crate::AudioPacket;
use crate::channel_chain::ChannelChain;
use crate::channel_ctl::ChannelCtl;
use crate::stream::Tap;
use crate::worker_meter::WorkerMeter;
use crossbeam_channel::{Sender, select};
use hugin_plugin_api::Demodulator;
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use tokio::sync::broadcast;

/// The thread that turns wideband IQ into one channel's audio. Dropping the
/// handle stops it.
pub(crate) struct ChannelWorker {
    meter: Arc<WorkerMeter>,
    ctl: Option<Sender<ChannelCtl>>,
    thread: Option<JoinHandle<()>>,
}

impl ChannelWorker {
    pub(crate) fn spawn(
        tap: Tap,
        freq_hz: f64,
        demod: Box<dyn Demodulator>,
        channel_rate: u32,
        audio: broadcast::Sender<Arc<AudioPacket>>,
    ) -> ChannelWorker {
        let (ctl, ctl_rx) = crossbeam_channel::unbounded();
        let meter = WorkerMeter::new(Arc::clone(&tap.dropped));
        let worker_meter = Arc::clone(&meter);
        let thread = thread::Builder::new()
            .name("hugin-channel".into())
            .spawn(move || {
                let listeners = audio.clone();
                let mut chain = ChannelChain::new(freq_hz, demod, channel_rate, audio);
                loop {
                    select! {
                        recv(tap.receiver()) -> frame => match frame {
                            // Nobody is listening: the frame is let go. The
                            // chain sees the gap when somebody does, and
                            // starts afresh.
                            Ok(_) if listeners.receiver_count() == 0 => {}
                            Ok(frame) => {
                                let _work = worker_meter.work();
                                chain.on_frame(&frame);
                            }
                            // The stream ended.
                            Err(_) => break,
                        },
                        recv(ctl_rx) -> msg => match msg {
                            Ok(ChannelCtl::Freq(hz)) => chain.set_freq(hz),
                            Ok(ChannelCtl::Demod { demod, channel_rate }) => {
                                chain.set_demod(demod, channel_rate)
                            }
                            Ok(ChannelCtl::Param { id, value }) => chain.set_param(&id, &value),
                            // The channel was removed.
                            Err(_) => break,
                        },
                    }
                }
            })
            .expect("failed to spawn a channel thread");
        ChannelWorker {
            meter,
            ctl: Some(ctl),
            thread: Some(thread),
        }
    }

    /// Whether the thread has ended, which while the stream runs it only
    /// does by failing.
    pub(crate) fn is_finished(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }

    /// What the thread costs.
    pub(crate) fn meter(&self) -> &WorkerMeter {
        &self.meter
    }

    pub(crate) fn send(&self, msg: ChannelCtl) {
        if let Some(ctl) = &self.ctl {
            let _ = ctl.send(msg);
        }
    }
}

impl Drop for ChannelWorker {
    fn drop(&mut self) {
        // Closing the control channel is the stop signal.
        self.ctl = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
