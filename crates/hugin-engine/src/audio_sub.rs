use crate::{AudioPacket, ClientCounters};
use bytes::Bytes;
use hugin_proto::{AudioCodec, Frame, MediaHeader, MediaKind, SubInfo};
use std::sync::Arc;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{broadcast, mpsc};
use tokio::task::JoinHandle;

/// Largest Opus packet for one 20 ms frame at the bit rates allowed here.
const MAX_OPUS_PACKET: usize = 1500;

const OPUS_BITRATES: std::ops::RangeInclusive<u32> = 6_000..=128_000;

enum Encoder {
    Pcm16,
    Opus(opus::Encoder),
}

impl Encoder {
    fn new(codec: AudioCodec) -> Result<Encoder, String> {
        match codec {
            AudioCodec::Pcm16 => Ok(Encoder::Pcm16),
            AudioCodec::Opus { bitrate } => {
                if !OPUS_BITRATES.contains(&bitrate) {
                    return Err(format!(
                        "Opus bit rate must be between {} and {} bit/s",
                        OPUS_BITRATES.start(),
                        OPUS_BITRATES.end()
                    ));
                }
                // The general audio mode: the speech mode is tuned for
                // voices and treats Morse tones and noise badly.
                let mut encoder = opus::Encoder::new(
                    AudioPacket::SAMPLE_RATE,
                    opus::Channels::Mono,
                    opus::Application::Audio,
                )
                .map_err(|err| format!("could not create an Opus encoder: {err}"))?;
                encoder
                    .set_bitrate(opus::Bitrate::Bits(bitrate as i32))
                    .map_err(|err| format!("could not set the Opus bit rate: {err}"))?;
                Ok(Encoder::Opus(encoder))
            }
        }
    }

    fn encode(&mut self, samples: &[f32]) -> Option<Bytes> {
        match self {
            Encoder::Pcm16 => {
                let mut out = Vec::with_capacity(samples.len() * 2);
                for &sample in samples {
                    let value = (sample.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
                    out.extend_from_slice(&value.to_le_bytes());
                }
                Some(Bytes::from(out))
            }
            Encoder::Opus(encoder) => {
                let mut out = vec![0u8; MAX_OPUS_PACKET];
                let len = encoder.encode_float(samples, &mut out).ok()?;
                out.truncate(len);
                Some(Bytes::from(out))
            }
        }
    }
}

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
        let mut encoder = Encoder::new(codec)?;
        let task = tokio::spawn(async move {
            let mut gap = false;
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
