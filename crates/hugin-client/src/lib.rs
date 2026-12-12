//! Client side of the Hugin protocol, without any GUI dependencies.

mod async_stream;
#[cfg(feature = "playback")]
mod audio_decoder;
#[cfg(feature = "playback")]
mod audio_output;
#[cfg(feature = "playback")]
mod audio_sink;
mod client;
mod client_error;
mod jitter_buffer;
mod server_event;

pub use async_stream::AsyncStream;
#[cfg(feature = "playback")]
pub use audio_decoder::AudioDecoder;
#[cfg(feature = "playback")]
pub use audio_output::AudioOutput;
#[cfg(feature = "playback")]
pub use audio_sink::AudioSink;
pub use client::Client;
pub use client_error::ClientError;
pub use jitter_buffer::JitterBuffer;
pub use server_event::ServerEvent;
