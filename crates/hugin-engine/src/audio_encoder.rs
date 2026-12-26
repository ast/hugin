use crate::AudioPacket;
use bytes::Bytes;
use hugin_proto::AudioCodec;

/// Largest Opus packet for one 20 ms frame at the bit rates allowed here.
const MAX_OPUS_PACKET: usize = 1500;

const OPUS_BITRATES: std::ops::RangeInclusive<u32> = 6_000..=128_000;

/// The share of packets the Opus encoder is told to expect lost.
const EXPECTED_LOSS_PERCENT: i32 = 10;

/// Makes the payload of an audio frame from a packet's samples, in the
/// codec a client asked for.
pub(crate) enum AudioEncoder {
    Pcm16,
    Opus(opus::Encoder),
}

impl AudioEncoder {
    pub(crate) fn new(codec: AudioCodec) -> Result<AudioEncoder, String> {
        match codec {
            AudioCodec::Pcm16 => Ok(AudioEncoder::Pcm16),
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
                // Over a network packets are lost. The encoder is told to
                // expect it, and leans less on the packet before; where
                // its mode allows it also sends, with each packet, a
                // coarse copy of the one before.
                encoder
                    .set_inband_fec(true)
                    .and_then(|()| encoder.set_packet_loss_perc(EXPECTED_LOSS_PERCENT))
                    .map_err(|err| format!("could not prepare Opus for packet loss: {err}"))?;
                Ok(AudioEncoder::Opus(encoder))
            }
        }
    }

    /// `None` if the encoder fails, which then costs the one packet.
    pub(crate) fn encode(&mut self, samples: &[f32]) -> Option<Bytes> {
        match self {
            AudioEncoder::Pcm16 => {
                let mut out = Vec::with_capacity(samples.len() * 2);
                for &sample in samples {
                    let value = (sample.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
                    out.extend_from_slice(&value.to_le_bytes());
                }
                Some(Bytes::from(out))
            }
            AudioEncoder::Opus(encoder) => {
                let mut out = vec![0u8; MAX_OPUS_PACKET];
                let len = encoder.encode_float(samples, &mut out).ok()?;
                out.truncate(len);
                Some(Bytes::from(out))
            }
        }
    }
}
