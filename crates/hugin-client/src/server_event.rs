use bytes::Bytes;
use hugin_proto::{MediaHeader, ServerMsg};

/// Anything the engine sends after the handshake.
#[derive(Debug, Clone, PartialEq)]
pub enum ServerEvent {
    Msg(ServerMsg),
    Media(MediaHeader, Bytes),
}
