use crate::AudioPacket;
use crate::channel_entry::ChannelEntry;
use crate::channel_worker::ChannelWorker;
use crate::running_stream::RunningStream;
use hugin_plugin_api::DemodEntry;
use hugin_proto::{ChannelState, WorkerStats};
use hugin_types::ChannelId;
use std::sync::Arc;
use tokio::sync::broadcast;
use tracing::error;

const MAX_CHANNELS: usize = 8;

/// The engine's channels, in the order they were made: the order clients
/// see them in.
#[derive(Default)]
pub(crate) struct Channels {
    entries: Vec<ChannelEntry>,
    /// Ids given so far; none is used twice.
    made: u32,
}

impl Channels {
    /// Makes a channel, and starts it if a stream is running.
    pub(crate) fn create(
        &mut self,
        freq_hz: f64,
        demod: &DemodEntry,
        stream: Option<&RunningStream>,
    ) -> Result<&ChannelEntry, String> {
        if self.entries.len() >= MAX_CHANNELS {
            return Err(format!("at most {MAX_CHANNELS} channels"));
        }
        self.made += 1;
        let mut entry = ChannelEntry::new(ChannelId(self.made), freq_hz, demod);
        if let Some(stream) = stream {
            entry.start(stream);
        }
        self.entries.push(entry);
        Ok(&self.entries[self.entries.len() - 1])
    }

    pub(crate) fn get_mut(&mut self, id: ChannelId) -> Result<&mut ChannelEntry, String> {
        self.entries
            .iter_mut()
            .find(|entry| entry.id == id)
            .ok_or_else(|| format!("there is no channel {id}"))
    }

    /// Removes a channel, which stops its thread and ends its audio.
    pub(crate) fn remove(&mut self, id: ChannelId) -> Result<(), String> {
        self.get_mut(id)?;
        self.entries.retain(|entry| entry.id != id);
        Ok(())
    }

    /// A channel's audio, if there is such a channel.
    pub(crate) fn audio(&self, id: ChannelId) -> Option<broadcast::Receiver<Arc<AudioPacket>>> {
        let entry = self.entries.iter().find(|entry| entry.id == id)?;
        Some(entry.audio.subscribe())
    }

    /// Whether anybody takes the audio of any channel.
    pub(crate) fn listened_to(&self) -> bool {
        self.entries
            .iter()
            .any(|entry| entry.audio.receiver_count() > 0)
    }

    /// Starts every channel that a stream just begun can carry.
    pub(crate) fn start_workers(&mut self, stream: &RunningStream) {
        for entry in &mut self.entries {
            entry.start(stream);
        }
    }

    /// Stops every channel's thread: the stream has ended.
    pub(crate) fn stop_workers(&mut self) {
        for entry in &mut self.entries {
            entry.worker = None;
        }
    }

    /// Takes away the threads that stopped by themselves, which while the
    /// stream runs they only do by failing. Returns their channels as
    /// they now are.
    pub(crate) fn reap_failed(&mut self, band: Option<(f64, f64)>) -> Vec<ChannelState> {
        let mut reaped = Vec::new();
        for entry in &mut self.entries {
            if entry
                .worker
                .as_ref()
                .is_some_and(ChannelWorker::is_finished)
            {
                error!(channel = %entry.id, "the channel's thread stopped by itself");
                entry.worker = None;
                reaped.push(entry.state(band));
            }
        }
        reaped
    }

    /// Every channel as clients see it; `band` as for `ChannelEntry::state`.
    pub(crate) fn states(&self, band: Option<(f64, f64)>) -> Vec<ChannelState> {
        self.entries.iter().map(|entry| entry.state(band)).collect()
    }

    /// What each running channel's thread costs.
    pub(crate) fn worker_stats(&self) -> impl Iterator<Item = WorkerStats> {
        self.entries.iter().filter_map(|entry| {
            let worker = entry.worker.as_ref()?;
            Some(worker.meter().stats(format!("channel {}", entry.id)))
        })
    }
}
