use thiserror::Error;

#[derive(Debug, Error)]
pub enum ProtoError {
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("malformed control message: {0}")]
    Postcard(#[from] postcard::Error),
    #[error("peer is not a Hugin endpoint (bad magic {0:02x?})")]
    BadMagic([u8; 4]),
    #[error("protocol version mismatch: this side speaks {ours}, the peer speaks {theirs}")]
    VersionMismatch { ours: u16, theirs: u16 },
    #[error("empty frame")]
    EmptyFrame,
    #[error("unknown frame tag {0}")]
    BadTag(u8),
    #[error("unknown media kind {0}")]
    BadMediaKind(u8),
    #[error("malformed spectrum frame")]
    BadSpectrumFrame,
    #[error("media frame shorter than its header")]
    TruncatedMedia,
    #[error("frame of {0} bytes exceeds the maximum frame length")]
    FrameTooLarge(usize),
    #[error("expected a control frame, got media")]
    NotControl,
}
