use crate::sample_ring::SampleRing;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// What the network side and the sound card's callback have in common.
/// The callback takes no lock: it must never wait for another thread.
pub(crate) struct Shared {
    /// Audio on its way to the callback.
    pub(crate) ring: SampleRing,
    /// Held while pushing, so that clones of the sink take turns. The
    /// callback has no part in it.
    pub(crate) pushing: Mutex<()>,
    /// Volume as the bits of an `f32`.
    pub(crate) volume: AtomicU32,
    /// How much to keep in hand before playing, in milliseconds.
    pub(crate) cushion_ms: AtomicU32,
    /// Times the sound card has asked for audio.
    pub(crate) callbacks: AtomicU64,
    /// Times playback ran out of audio, as the callback last counted.
    pub(crate) underruns: AtomicU64,
    /// Times the callback dropped audio because too much had queued up.
    pub(crate) overflows: AtomicU64,
    /// Times audio did not fit in the ring: the callback was not running.
    pub(crate) refused: AtomicU64,
    /// What the sound card last reported as having gone wrong. Written
    /// where the audio system reports errors, never by the callback that
    /// delivers audio.
    pub(crate) error: Mutex<Option<String>>,
}

/// Where decoded audio is handed to the sound card. Cheap to clone and
/// usable from any thread.
#[derive(Clone)]
pub struct AudioSink {
    pub(crate) shared: Arc<Shared>,
}

impl AudioSink {
    /// Queues 48 kHz mono samples for playback.
    pub fn push(&self, samples: &[f32]) {
        let _turn = self
            .shared
            .pushing
            .lock()
            .unwrap_or_else(|err| err.into_inner());
        if self.shared.ring.push(samples) < samples.len() {
            self.shared.refused.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Sets how much audio is kept in hand before it is played, in
    /// milliseconds: more for a link whose packets come unevenly.
    pub fn set_cushion_ms(&self, ms: u32) {
        self.shared.cushion_ms.store(ms, Ordering::Relaxed);
    }

    /// Linear gain; 1.0 plays the audio as the engine delivered it.
    pub fn set_volume(&self, volume: f32) {
        self.shared
            .volume
            .store(volume.clamp(0.0, 4.0).to_bits(), Ordering::Relaxed);
    }

    /// Times playback ran out of audio and times a backlog was cut.
    pub fn glitches(&self) -> (u64, u64) {
        let shared = &self.shared;
        (
            shared.underruns.load(Ordering::Relaxed),
            shared.overflows.load(Ordering::Relaxed) + shared.refused.load(Ordering::Relaxed),
        )
    }

    /// The latest error of the sound card since playback was opened, if
    /// there was one. After some errors nothing more is played.
    pub fn error(&self) -> Option<String> {
        self.shared
            .error
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .clone()
    }

    /// Times the sound card has asked for audio; it stands still if the
    /// output is not running.
    pub fn callbacks(&self) -> u64 {
        self.shared.callbacks.load(Ordering::Relaxed)
    }
}
