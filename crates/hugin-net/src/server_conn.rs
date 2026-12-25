use crate::frame_reader::BoxedRead;
use crate::lanes::LaneQueues;
use crate::link::{CLOSED_BROKEN, CLOSED_BY_US};
use crate::quic_config::HANDSHAKE_TIMEOUT;
use crate::{FrameReader, Lanes, Link, NetError};
use futures_util::SinkExt;
use hugin_proto::{Frame, FrameCodec, read_preamble, write_preamble};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::sync::Notify;
use tokio::sync::mpsc;
use tokio::time::timeout;
use tokio_util::codec::FramedWrite;

type BoxedWrite = Box<dyn AsyncWrite + Send + Unpin>;

/// First byte of a stream the engine opens: what it carries.
pub(crate) const STREAM_SPECTRUM: u8 = 1;
/// Audio frames too large for a datagram.
pub(crate) const STREAM_AUDIO: u8 = 2;

/// How long a closing engine waits for the client to have taken the last
/// of the control lane.
const LAST_WORDS: Duration = Duration::from_secs(1);

/// An accepted connection, before anything has been said on it.
pub struct ServerConn {
    transport: Transport,
}

enum Transport {
    Stream(BoxedRead, BoxedWrite),
    Quic(quinn::Connection),
}

impl ServerConn {
    /// A connection that is one stream of bytes, as on a Unix socket: the
    /// lanes share it.
    pub fn from_stream<S>(stream: S) -> ServerConn
    where
        S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
    {
        let (read, write) = tokio::io::split(stream);
        ServerConn {
            transport: Transport::Stream(Box::new(read), Box::new(write)),
        }
    }

    pub(crate) fn quic(connection: quinn::Connection) -> ServerConn {
        ServerConn {
            transport: Transport::Quic(connection),
        }
    }

    /// Says which protocol this end speaks, hears the same from the
    /// client, and sets the lanes up. From here on the engine fills the
    /// lanes and reads the client's control frames.
    pub async fn start(self) -> Result<(FrameReader, Lanes, Link), NetError> {
        timeout(HANDSHAKE_TIMEOUT, self.start_untimed())
            .await
            .map_err(|_| NetError::Timeout("the client to say what protocol it speaks"))?
    }

    async fn start_untimed(self) -> Result<(FrameReader, Lanes, Link), NetError> {
        let (lanes, queues) = Lanes::new();
        match self.transport {
            Transport::Stream(mut read, mut write) => {
                write_preamble(&mut write).await?;
                read_preamble(&mut read).await?;
                let link = Link::local();
                tokio::spawn(write_stream(write, queues, link.ended()));
                Ok((FrameReader::new(read), lanes, link))
            }
            Transport::Quic(connection) => {
                // The client opens the control stream by speaking first.
                let (mut control, mut read) = connection.accept_bi().await.map_err(closed)?;
                write_preamble(&mut control).await?;
                read_preamble(&mut read).await?;
                let spectrum = open_media(&connection, STREAM_SPECTRUM).await?;
                let audio = open_media(&connection, STREAM_AUDIO).await?;

                tokio::spawn(write_control(connection.clone(), control, queues.control));
                tokio::spawn(write_lane(connection.clone(), spectrum, queues.spectrum));
                tokio::spawn(write_audio(connection.clone(), audio, queues.audio));
                Ok((
                    FrameReader::new(Box::new(read)),
                    lanes,
                    Link::quic(connection),
                ))
            }
        }
    }
}

fn closed(err: impl std::fmt::Display) -> NetError {
    NetError::Closed(err.to_string())
}

async fn open_media(
    connection: &quinn::Connection,
    kind: u8,
) -> Result<quinn::SendStream, NetError> {
    let mut stream = connection.open_uni().await.map_err(closed)?;
    stream.write_all(&[kind]).await.map_err(closed)?;
    Ok(stream)
}

/// One stream for everything: what is most urgent goes first, but a write
/// in progress is waited for whatever it carries.
async fn write_stream(write: BoxedWrite, mut queues: LaneQueues, ended: Arc<Notify>) {
    let mut frames = FramedWrite::new(write, FrameCodec::new());
    loop {
        let frame = tokio::select! {
            biased;
            frame = queues.control.recv() => match frame {
                Some(frame) => frame,
                // The engine is done with this client.
                None => break,
            },
            Some(frame) = queues.audio.recv() => frame,
            Some(frame) = queues.spectrum.recv() => frame,
        };
        // A client that takes nothing is not waited for once the engine
        // has closed the connection: the socket is closed under it.
        tokio::select! {
            sent = frames.send(frame) => if sent.is_err() {
                break;
            },
            _ = ended.notified() => return,
        }
    }
    let _ = frames.get_mut().shutdown().await;
}

async fn write_control(
    connection: quinn::Connection,
    stream: quinn::SendStream,
    mut queue: mpsc::Receiver<Frame>,
) {
    let mut frames = FramedWrite::new(stream, FrameCodec::new());
    while let Some(frame) = queue.recv().await {
        if frames.send(frame).await.is_err() {
            connection.close(CLOSED_BROKEN, b"control lane broken");
            return;
        }
    }
    // The engine is done with this client: let it have what was said
    // last, then end the connection.
    let stream = frames.get_mut();
    let _ = stream.finish();
    let _ = timeout(LAST_WORDS, stream.stopped()).await;
    connection.close(CLOSED_BY_US, b"closed by the engine");
}

async fn write_lane(
    connection: quinn::Connection,
    stream: quinn::SendStream,
    mut queue: mpsc::Receiver<Frame>,
) {
    let mut frames = FramedWrite::new(stream, FrameCodec::new());
    while let Some(frame) = queue.recv().await {
        if frames.send(frame).await.is_err() {
            connection.close(CLOSED_BROKEN, b"media lane broken");
            return;
        }
    }
}

/// Audio goes as datagrams, which wait for nothing and are not sent
/// again: a packet that is lost is 20 ms the listener's decoder fills in.
/// What does not fit in one takes the stream.
async fn write_audio(
    connection: quinn::Connection,
    stream: quinn::SendStream,
    mut queue: mpsc::Receiver<Frame>,
) {
    let mut frames = FramedWrite::new(stream, FrameCodec::new());
    while let Some(frame) = queue.recv().await {
        let datagram = frame.to_datagram();
        let fits = connection
            .max_datagram_size()
            .is_some_and(|max| datagram.len() <= max);
        let sent = if fits {
            match connection.send_datagram(datagram) {
                Ok(()) => Ok(()),
                Err(quinn::SendDatagramError::ConnectionLost(_)) => Err(()),
                // The path's size changed under us, or the other end
                // takes none: the stream will do.
                Err(_) => frames.send(frame).await.map_err(|_| ()),
            }
        } else {
            frames.send(frame).await.map_err(|_| ())
        };
        if sent.is_err() {
            connection.close(CLOSED_BROKEN, b"audio lane broken");
            return;
        }
    }
}
