//! Wire protocol between the engine daemon and its clients.
//!
//! A connection starts with a fixed 6-byte preamble in each direction
//! (`MAGIC` + `PROTO_VERSION`), followed by frames: length-delimited on a
//! stream, the body alone in a datagram. A frame
//! is either a control message (`postcard`) or media (a fixed header plus a
//! raw payload). The client's first frame is `Hello`; the engine answers with
//! `ServerHello`. After that the client sends `ClientMsg` and the engine sends
//! `ServerMsg` and media frames.
//!
//! `postcard` is not self-describing: any change to a message type requires
//! bumping `PROTO_VERSION`.

mod access;
mod audio_codec;
mod audio_format;
mod channel_config;
mod channel_state;
mod channel_status;
mod client_msg;
mod client_stats;
mod command;
mod demod_desc;
mod device_state;
mod endpoint;
mod engine_state;
mod engine_stats;
mod frame;
mod frame_codec;
mod hello;
mod media_header;
mod media_kind;
mod preamble;
mod proto_error;
mod server_hello;
mod server_msg;
mod spectrum_config;
mod spectrum_frame;
mod spectrum_source;
mod state_change;
mod stream_spec;
mod stream_stats;
mod stream_status;
mod sub_info;
mod traces;
mod welcome;
mod window_kind;
mod worker_stats;

pub use access::Access;
pub use audio_codec::AudioCodec;
pub use audio_format::{AUDIO_PACKET_SAMPLES, AUDIO_PACKET_US, AUDIO_SAMPLE_RATE};
pub use channel_config::ChannelConfig;
pub use channel_state::ChannelState;
pub use channel_status::ChannelStatus;
pub use client_msg::ClientMsg;
pub use client_stats::ClientStats;
pub use command::Command;
pub use demod_desc::DemodDesc;
pub use device_state::DeviceState;
pub use endpoint::Endpoint;
pub use engine_state::EngineState;
pub use engine_stats::EngineStats;
pub use frame::Frame;
pub use frame_codec::FrameCodec;
pub use hello::Hello;
pub use media_header::MediaHeader;
pub use media_kind::MediaKind;
pub use preamble::{exchange_preamble, read_preamble, write_preamble};
pub use proto_error::ProtoError;
pub use server_hello::ServerHello;
pub use server_msg::ServerMsg;
pub use spectrum_config::SpectrumConfig;
pub use spectrum_frame::SpectrumFrame;
pub use spectrum_source::SpectrumSource;
pub use state_change::StateChange;
pub use stream_spec::StreamSpec;
pub use stream_stats::StreamStats;
pub use stream_status::StreamStatus;
pub use sub_info::SubInfo;
pub use traces::Traces;
pub use welcome::Welcome;
pub use window_kind::WindowKind;
pub use worker_stats::WorkerStats;

/// First four bytes sent by each side.
pub const MAGIC: [u8; 4] = *b"HUGN";

/// Both sides must use exactly the same version.
pub const PROTO_VERSION: u16 = 13;

/// The UDP port an engine listens on when none is given.
pub const DEFAULT_PORT: u16 = 7373;

/// The mDNS service type under which an engine listening for QUIC may
/// announce itself on the local network.
pub const MDNS_SERVICE: &str = "_hugin._udp.local.";

/// Largest frame body (tag byte included) either side will send or accept.
pub const MAX_FRAME_LEN: usize = 1 << 20;
