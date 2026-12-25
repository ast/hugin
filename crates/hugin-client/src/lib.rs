//! Client side of the Hugin protocol, without any GUI dependencies.

#[cfg(feature = "playback")]
mod audio_decoder;
#[cfg(feature = "playback")]
mod audio_output;
#[cfg(feature = "playback")]
mod audio_sink;
#[cfg(feature = "playback")]
mod audio_timeline;
mod backoff;
mod client;
mod client_error;
mod jitter_buffer;
mod jitter_meter;
mod net_config;
mod pcm;
mod reconnect;
#[cfg(any(feature = "playback", test))]
mod sample_ring;
mod server_event;

#[cfg(feature = "playback")]
pub use audio_decoder::AudioDecoder;
#[cfg(feature = "playback")]
pub use audio_output::AudioOutput;
#[cfg(feature = "playback")]
pub use audio_sink::AudioSink;
#[cfg(feature = "playback")]
pub use audio_timeline::AudioTimeline;
pub use backoff::Backoff;
pub use client::Client;
pub use client_error::ClientError;
pub use jitter_buffer::JitterBuffer;
pub use jitter_meter::JitterMeter;
pub use net_config::NetConfig;
pub use pcm::{SAMPLE_RATE, decode_pcm16, write_wav};
pub use reconnect::Reconnect;
pub use server_event::ServerEvent;
