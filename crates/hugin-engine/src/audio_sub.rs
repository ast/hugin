use crate::audio_encoder::AudioEncoder;
use crate::{AudioPacket, ClientCounters};
use hugin_proto::{AudioCodec, Frame, MediaHeader, MediaKind, SubInfo};
use std::sync::Arc;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{broadcast, mpsc};
use tokio::task::JoinHandle;

/// One client's audio subscription: a task that encodes a channel's audio
/// and hands the frames to the connection. Dropping it ends the task.
pub(crate) struct AudioSub {
    task: JoinHandle<()>,
}

impl AudioSub {
    /// `frames` is the connection's queue of media to send. When it is full
    /// the client is not keeping up, and packets are dropped.
    pub(crate) fn start(
        sub: u32,
        codec: AudioCodec,
        mut packets: broadcast::Receiver<Arc<AudioPacket>>,
        frames: mpsc::Sender<Frame>,
        counters: Arc<ClientCounters>,
    ) -> Result<(AudioSub, SubInfo), String> {
        let mut encoder = AudioEncoder::new(codec)?;
        let task = tokio::spawn(async move {
            // The first packet is marked as owing nothing to what came
            // before: the client may just have listened to another
            // channel on the same clock.
            let mut gap = true;
            loop {
                let packet = match packets.recv().await {
                    Ok(packet) => packet,
                    Err(RecvError::Lagged(missed)) => {
                        counters.add_audio_packets(missed);
                        gap = true;
                        continue;
                    }
                    // The channel was removed.
                    Err(RecvError::Closed) => return,
                };
                let Some(payload) = encoder.encode(&packet.samples) else {
                    continue;
                };
                let header = MediaHeader {
                    sub,
                    t: packet.t,
                    flags: if gap || packet.discontinuity {
                        MediaHeader::FLAG_DISCONTINUITY
                    } else {
                        0
                    },
                    kind: MediaKind::Audio,
                    level: MediaHeader::level_of(packet.level_dbfs),
                };
                match frames.try_send(Frame::Media(header, payload)) {
                    Ok(()) => gap = false,
                    Err(mpsc::error::TrySendError::Full(_)) => {
                        counters.add_audio_packets(1);
                        gap = true;
                    }
                    Err(mpsc::error::TrySendError::Closed(_)) => return,
                }
            }
        });
        let info = SubInfo::Audio {
            sample_rate: AudioPacket::SAMPLE_RATE,
            channels: 1,
        };
        Ok((AudioSub { task }, info))
    }
}

impl Drop for AudioSub {
    fn drop(&mut self) {
        self.task.abort();
    }
}
