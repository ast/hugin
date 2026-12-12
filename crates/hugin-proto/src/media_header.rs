use crate::{MediaKind, ProtoError};
use bytes::{Buf, BufMut, Bytes, BytesMut};
use hugin_types::StreamTime;

/// Fixed header of a media frame. Laid out by hand, little-endian, so the hot
/// path does not go through serde.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MediaHeader {
    /// The subscription this frame belongs to (chosen by the client).
    pub sub: u32,
    /// Stream time of the first sample that contributed to the payload.
    pub t: StreamTime,
    pub flags: u16,
    pub kind: MediaKind,
}

impl MediaHeader {
    /// Encoded size in bytes: sub, time, flags, kind, one reserved byte.
    pub const LEN: usize = 16;

    /// Samples were lost between the previous frame and this one.
    pub const FLAG_DISCONTINUITY: u16 = 1 << 0;

    pub(crate) fn write(&self, dst: &mut BytesMut) {
        dst.put_u32_le(self.sub);
        dst.put_u64_le(self.t.0);
        dst.put_u16_le(self.flags);
        dst.put_u8(self.kind as u8);
        dst.put_u8(0);
    }

    pub(crate) fn read(src: &mut Bytes) -> Result<MediaHeader, ProtoError> {
        if src.len() < Self::LEN {
            return Err(ProtoError::TruncatedMedia);
        }
        let sub = src.get_u32_le();
        let t = StreamTime(src.get_u64_le());
        let flags = src.get_u16_le();
        let kind = MediaKind::try_from(src.get_u8())?;
        src.advance(1);
        Ok(MediaHeader {
            sub,
            t,
            flags,
            kind,
        })
    }
}
