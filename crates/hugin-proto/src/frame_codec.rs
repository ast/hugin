use crate::{Frame, MAX_FRAME_LEN, ProtoError};
use bytes::{BufMut, BytesMut};
use tokio_util::codec::{Decoder, Encoder, LengthDelimitedCodec};

/// Frames are a `u32` little-endian body length followed by the body.
#[derive(Debug)]
pub struct FrameCodec {
    inner: LengthDelimitedCodec,
}

impl FrameCodec {
    pub fn new() -> Self {
        let inner = LengthDelimitedCodec::builder()
            .little_endian()
            .length_field_length(4)
            .max_frame_length(MAX_FRAME_LEN)
            .new_codec();
        FrameCodec { inner }
    }
}

impl Default for FrameCodec {
    fn default() -> Self {
        Self::new()
    }
}

impl Decoder for FrameCodec {
    type Item = Frame;
    type Error = ProtoError;

    fn decode(&mut self, src: &mut BytesMut) -> Result<Option<Frame>, ProtoError> {
        match self.inner.decode(src)? {
            Some(body) => Frame::from_body(body.freeze()).map(Some),
            None => Ok(None),
        }
    }
}

impl Encoder<Frame> for FrameCodec {
    type Error = ProtoError;

    fn encode(&mut self, frame: Frame, dst: &mut BytesMut) -> Result<(), ProtoError> {
        let len = frame.body_len();
        if len > MAX_FRAME_LEN {
            return Err(ProtoError::FrameTooLarge(len));
        }
        dst.reserve(4 + len);
        dst.put_u32_le(len as u32);
        frame.write_body(dst);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ClientMsg, MediaHeader, MediaKind};
    use bytes::Bytes;
    use hugin_types::StreamTime;

    fn round_trip(frame: Frame) -> Frame {
        let mut codec = FrameCodec::new();
        let mut buf = BytesMut::new();
        codec.encode(frame, &mut buf).unwrap();
        let decoded = codec.decode(&mut buf).unwrap().expect("a whole frame");
        assert!(buf.is_empty());
        decoded
    }

    #[test]
    fn control_round_trip() {
        let msg = ClientMsg::Ping(42);
        let frame = round_trip(Frame::control(&msg).unwrap());
        assert_eq!(frame.decode_control::<ClientMsg>().unwrap(), msg);
    }

    #[test]
    fn media_round_trip() {
        let header = MediaHeader {
            sub: 7,
            t: StreamTime(123_456_789),
            flags: MediaHeader::FLAG_DISCONTINUITY,
            kind: MediaKind::Spectrum,
            level: MediaHeader::NO_LEVEL,
        };
        let payload = Bytes::from_static(&[1, 2, 3, 4, 5]);
        let frame = Frame::Media(header, payload);
        assert_eq!(round_trip(frame.clone()), frame);
    }

    #[test]
    fn partial_frame_waits_for_more() {
        let mut codec = FrameCodec::new();
        let mut whole = BytesMut::new();
        codec
            .encode(Frame::control(&ClientMsg::Ping(1)).unwrap(), &mut whole)
            .unwrap();

        let mut buf = BytesMut::from(&whole[..whole.len() - 1]);
        assert!(codec.decode(&mut buf).unwrap().is_none());
        buf.put_u8(whole[whole.len() - 1]);
        assert!(codec.decode(&mut buf).unwrap().is_some());
    }

    #[test]
    fn two_frames_in_one_buffer() {
        let mut codec = FrameCodec::new();
        let mut buf = BytesMut::new();
        codec
            .encode(Frame::control(&ClientMsg::Ping(1)).unwrap(), &mut buf)
            .unwrap();
        codec
            .encode(Frame::control(&ClientMsg::Ping(2)).unwrap(), &mut buf)
            .unwrap();

        let a = codec.decode(&mut buf).unwrap().unwrap();
        let b = codec.decode(&mut buf).unwrap().unwrap();
        assert_eq!(a.decode_control::<ClientMsg>().unwrap(), ClientMsg::Ping(1));
        assert_eq!(b.decode_control::<ClientMsg>().unwrap(), ClientMsg::Ping(2));
    }

    #[test]
    fn oversized_frame_is_refused() {
        let mut codec = FrameCodec::new();
        let mut buf = BytesMut::new();
        let frame = Frame::Control(Bytes::from(vec![0u8; MAX_FRAME_LEN]));
        assert!(matches!(
            codec.encode(frame, &mut buf),
            Err(ProtoError::FrameTooLarge(_))
        ));

        let mut incoming = BytesMut::new();
        incoming.put_u32_le(MAX_FRAME_LEN as u32 + 1);
        assert!(codec.decode(&mut incoming).is_err());
    }

    #[test]
    fn bad_tag_and_truncated_media() {
        let mut codec = FrameCodec::new();

        let mut buf = BytesMut::new();
        buf.put_u32_le(1);
        buf.put_u8(9);
        assert!(matches!(codec.decode(&mut buf), Err(ProtoError::BadTag(9))));

        let mut buf = BytesMut::new();
        buf.put_u32_le(3);
        buf.put_slice(&[1, 0, 0]);
        assert!(matches!(
            codec.decode(&mut buf),
            Err(ProtoError::TruncatedMedia)
        ));
    }
}
