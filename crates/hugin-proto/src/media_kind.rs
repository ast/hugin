use crate::ProtoError;

/// What a media frame's payload contains.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum MediaKind {
    Spectrum = 1,
    Audio = 2,
}

impl TryFrom<u8> for MediaKind {
    type Error = ProtoError;

    fn try_from(value: u8) -> Result<Self, ProtoError> {
        match value {
            1 => Ok(MediaKind::Spectrum),
            2 => Ok(MediaKind::Audio),
            other => Err(ProtoError::BadMediaKind(other)),
        }
    }
}
