use crate::JitterBuffer;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

pub(crate) struct Shared {
    pub(crate) buffer: Mutex<JitterBuffer>,
    /// Volume as the bits of an `f32`.
    pub(crate) volume: AtomicU32,
    /// Times the sound card has asked for audio.
    pub(crate) callbacks: AtomicU64,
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
        self.shared.buffer.lock().unwrap().push(samples);
    }

    /// Linear gain; 1.0 plays the audio as the engine delivered it.
    pub fn set_volume(&self, volume: f32) {
        self.shared
            .volume
            .store(volume.clamp(0.0, 4.0).to_bits(), Ordering::Relaxed);
    }

    /// Times playback ran out of audio and times a backlog was cut.
    pub fn glitches(&self) -> (u64, u64) {
        let buffer = self.shared.buffer.lock().unwrap();
        (buffer.underruns(), buffer.overflows())
    }

    /// Times the sound card has asked for audio; it stands still if the
    /// output is not running.
    pub fn callbacks(&self) -> u64 {
        self.shared.callbacks.load(Ordering::Relaxed)
    }
}
