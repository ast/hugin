//! The audio every engine sends: mono, at one rate, in packets of one
//! length, whatever the codec.

/// Samples per second.
pub const AUDIO_SAMPLE_RATE: u32 = 48_000;

/// The time one packet holds, in microseconds.
pub const AUDIO_PACKET_US: u64 = 20_000;

/// The samples one packet holds.
pub const AUDIO_PACKET_SAMPLES: usize =
    (AUDIO_SAMPLE_RATE as u64 * AUDIO_PACKET_US / 1_000_000) as usize;
