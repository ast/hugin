use crate::{MediaHeader, ProtoError};
use bytes::{Buf, BufMut, Bytes, BytesMut};
use serde::{Serialize, de::DeserializeOwned};

const TAG_CONTROL: u8 = 0;
const TAG_MEDIA: u8 = 1;

/// One unit on the wire: length-delimited on a stream, alone in a datagram.
#[derive(Debug, Clone, PartialEq)]
pub enum Frame {
    /// A `postcard`-encoded control message.
    Control(Bytes),
    /// Spectrum rows, audio packets and similar: fixed header plus raw payload.
    Media(MediaHeader, Bytes),
}

impl Frame {
    pub fn control<T: Serialize>(msg: &T) -> Result<Frame, ProtoError> {
        Ok(Frame::Control(Bytes::from(postcard::to_stdvec(msg)?)))
    }

    pub fn decode_control<T: DeserializeOwned>(&self) -> Result<T, ProtoError> {
        match self {
            Frame::Control(bytes) => Ok(postcard::from_bytes(bytes)?),
            Frame::Media(..) => Err(ProtoError::NotControl),
        }
    }

    /// Length of the frame body: tag byte, header and payload, without the
    /// length prefix.
    pub(crate) fn body_len(&self) -> usize {
        match self {
            Frame::Control(bytes) => 1 + bytes.len(),
            Frame::Media(_, payload) => 1 + MediaHeader::LEN + payload.len(),
        }
    }

    pub(crate) fn write_body(&self, dst: &mut BytesMut) {
        match self {
            Frame::Control(bytes) => {
                dst.put_u8(TAG_CONTROL);
                dst.put_slice(bytes);
            }
            Frame::Media(header, payload) => {
                dst.put_u8(TAG_MEDIA);
                header.write(dst);
                dst.put_slice(payload);
            }
        }
    }

    /// The frame as it travels where the transport keeps packets apart
    /// by itself (a QUIC datagram): the body, with no length before it.
    pub fn to_datagram(&self) -> Bytes {
        let mut body = BytesMut::with_capacity(self.body_len());
        self.write_body(&mut body);
        body.freeze()
    }

    /// A frame from its body: all of a datagram, or what the length on a
    /// stream delimits.
    pub fn from_body(mut body: Bytes) -> Result<Frame, ProtoError> {
        if body.is_empty() {
            return Err(ProtoError::EmptyFrame);
        }
        match body.get_u8() {
            TAG_CONTROL => Ok(Frame::Control(body)),
            TAG_MEDIA => {
                let header = MediaHeader::read(&mut body)?;
                Ok(Frame::Media(header, body))
            }
            tag => Err(ProtoError::BadTag(tag)),
        }
    }
}
