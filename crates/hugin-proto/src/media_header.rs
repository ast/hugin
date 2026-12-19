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
    /// With audio, the level of the signal it was made from, as
    /// `level_of` writes it; `NO_LEVEL` where there is none to tell.
    pub level: u8,
}

impl MediaHeader {
    /// Encoded size in bytes: sub, time, flags, kind, level.
    pub const LEN: usize = 16;

    /// No level is told.
    pub const NO_LEVEL: u8 = 0;

    /// Levels are told in steps of this many dB, down from 0 dBFS: as
    /// fine as the spectrum's, and reaching as far down.
    pub const LEVEL_STEP_DB: f32 = 0.75;

    /// A level in dBFS as the header carries it: in steps of
    /// `LEVEL_STEP_DB` from -190.5 to 0 dBFS, what is outside that being the nearest end.
    pub fn level_of(dbfs: Option<f32>) -> u8 {
        match dbfs {
            Some(dbfs) if dbfs.is_finite() => (255.0 + dbfs / Self::LEVEL_STEP_DB)
                .round()
                .clamp(1.0, 255.0) as u8,
            // Silence itself is as weak as can be told.
            Some(dbfs) if dbfs == f32::NEG_INFINITY => 1,
            _ => Self::NO_LEVEL,
        }
    }

    /// The level the header carries, in dBFS, if it carries one.
    pub fn level_dbfs(&self) -> Option<f32> {
        (self.level != Self::NO_LEVEL).then_some((self.level as f32 - 255.0) * Self::LEVEL_STEP_DB)
    }

    /// Samples were lost between the previous frame and this one.
    pub const FLAG_DISCONTINUITY: u16 = 1 << 0;

    pub(crate) fn write(&self, dst: &mut BytesMut) {
        dst.put_u32_le(self.sub);
        dst.put_u64_le(self.t.0);
        dst.put_u16_le(self.flags);
        dst.put_u8(self.kind as u8);
        dst.put_u8(self.level);
    }

    pub(crate) fn read(src: &mut Bytes) -> Result<MediaHeader, ProtoError> {
        if src.len() < Self::LEN {
            return Err(ProtoError::TruncatedMedia);
        }
        let sub = src.get_u32_le();
        let t = StreamTime(src.get_u64_le());
        let flags = src.get_u16_le();
        let kind = MediaKind::try_from(src.get_u8())?;
        let level = src.get_u8();
        Ok(MediaHeader {
            sub,
            t,
            flags,
            kind,
            level,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_are_told_in_steps() {
        let header = |dbfs| MediaHeader {
            sub: 1,
            t: StreamTime(0),
            flags: 0,
            kind: MediaKind::Audio,
            level: MediaHeader::level_of(dbfs),
        };
        assert_eq!(header(None).level_dbfs(), None);
        assert_eq!(header(Some(0.0)).level_dbfs(), Some(0.0));
        assert_eq!(header(Some(-73.26)).level_dbfs(), Some(-73.5));
        // Outside what can be told, the nearest end.
        assert_eq!(header(Some(12.0)).level_dbfs(), Some(0.0));
        assert_eq!(header(Some(-300.0)).level_dbfs(), Some(-190.5));
        assert_eq!(header(Some(f32::NEG_INFINITY)).level_dbfs(), Some(-190.5));
        assert_eq!(header(Some(f32::NAN)).level_dbfs(), None);
    }

    #[test]
    fn the_level_survives_the_wire() {
        let header = MediaHeader {
            sub: 9,
            t: StreamTime(55),
            flags: MediaHeader::FLAG_DISCONTINUITY,
            kind: MediaKind::Audio,
            level: MediaHeader::level_of(Some(-42.0)),
        };
        let mut wire = BytesMut::new();
        header.write(&mut wire);
        assert_eq!(wire.len(), MediaHeader::LEN);
        assert_eq!(MediaHeader::read(&mut wire.freeze()).unwrap(), header);
    }
}
