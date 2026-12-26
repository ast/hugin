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
#[cfg(feature = "discovery")]
mod discovery;
mod discovery_error;
mod engine_ref;
mod found_engine;
mod jitter_buffer;
mod jitter_meter;
mod net_config;
mod pcm;
#[cfg(feature = "playback")]
mod player;
mod reconnect;
#[cfg(any(feature = "playback", test))]
mod sample_ring;
mod server_event;
mod unknown_engine;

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
#[cfg(feature = "discovery")]
pub use discovery::{Discovery, DiscoveryEvent, discover, resolve};
pub use discovery_error::DiscoveryError;
pub use engine_ref::EngineRef;
pub use found_engine::{FoundEngine, pick};
// What a client's users meet of the network crate, so that they need
// not depend on it themselves.
pub use hugin_net::{Fingerprint, KnownEngines, LinkStats, PublicKey};
pub use jitter_buffer::JitterBuffer;
pub use jitter_meter::JitterMeter;
pub use net_config::NetConfig;
pub use pcm::{SAMPLE_RATE, decode_pcm16, write_wav};
#[cfg(feature = "playback")]
pub use player::Player;
pub use reconnect::Reconnect;
pub use server_event::ServerEvent;
pub use unknown_engine::UnknownEngine;
