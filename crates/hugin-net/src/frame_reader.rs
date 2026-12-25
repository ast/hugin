use crate::NetError;
use futures_util::StreamExt;
use hugin_proto::{Frame, FrameCodec};
use tokio::io::AsyncRead;
use tokio_util::codec::FramedRead;

pub(crate) type BoxedRead = Box<dyn AsyncRead + Send + Unpin>;

/// The control frames a client sends its engine, as they arrive.
pub struct FrameReader {
    frames: FramedRead<BoxedRead, FrameCodec>,
}

impl FrameReader {
    pub(crate) fn new(read: BoxedRead) -> FrameReader {
        FrameReader {
            frames: FramedRead::new(read, FrameCodec::new()),
        }
    }

    /// `None` when the client has closed the connection.
    pub async fn next(&mut self) -> Option<Result<Frame, NetError>> {
        Some(self.frames.next().await?.map_err(NetError::from))
    }
}
