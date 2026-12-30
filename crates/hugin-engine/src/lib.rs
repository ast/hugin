//! The Hugin engine: owns the receiver and all DSP, and serves clients over
//! Unix sockets or QUIC.
//!
//! A single controller thread owns the engine state. Connections run on the
//! tokio runtime and talk to it through an `EngineHandle`. Samples flow from
//! the receiver through `stream::FanOut` to the DSP threads.

mod audio_encoder;
mod audio_packet;
mod audio_sub;
mod channel_chain;
mod channel_ctl;
mod channel_entry;
mod channel_worker;
mod channels;
mod client_counters;
mod conn_error;
mod connection;
mod controller;
mod controller_msg;
mod engine;
mod engine_config;
mod engine_gone;
mod engine_handle;
mod joined;
mod leave_guard;
mod open_device;
mod running_stream;
mod server;
mod spectrum_row;
mod spectrum_sub;
mod spectrum_worker;
mod state_event;
pub mod stream;
mod sub;
mod subscriptions;
mod windower;
mod worker_meter;

pub use audio_packet::AudioPacket;
pub use client_counters::ClientCounters;
pub(crate) use conn_error::ConnError;
pub(crate) use connection::run_connection;
pub use engine::Engine;
pub use engine_config::EngineConfig;
pub use engine_gone::EngineGone;
pub use engine_handle::EngineHandle;
pub use joined::Joined;
pub use server::{bind_unix, serve_quic, serve_unix};
pub use spectrum_row::SpectrumRow;
pub use state_event::StateEvent;
