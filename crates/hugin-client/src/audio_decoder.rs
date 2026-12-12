use hugin_proto::AudioCodec;

/// Turns the payload of audio frames back into samples.
pub enum AudioDecoder {
    Pcm16,
    Opus(opus::Decoder),
}

impl AudioDecoder {
    /// Samples per second of everything the engine sends.
    pub const SAMPLE_RATE: u32 = 48_000;

    /// Longest Opus frame: 120 ms.
    const MAX_FRAME: usize = 5760;

    pub fn new(codec: AudioCodec) -> Result<AudioDecoder, String> {
        match codec {
            AudioCodec::Pcm16 => Ok(AudioDecoder::Pcm16),
            AudioCodec::Opus { .. } => opus::Decoder::new(Self::SAMPLE_RATE, opus::Channels::Mono)
                .map(AudioDecoder::Opus)
                .map_err(|err| format!("could not create an Opus decoder: {err}")),
        }
    }

    /// Appends the decoded samples of one frame to `out`. A frame that
    /// cannot be decoded adds nothing.
    pub fn decode(&mut self, payload: &[u8], out: &mut Vec<f32>) {
        match self {
            AudioDecoder::Pcm16 => {
                out.extend(
                    payload
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|b| i16::from_le_bytes(*b) as f32 / 32768.0),
                );
            }
            AudioDecoder::Opus(decoder) => {
                let start = out.len();
                out.resize(start + Self::MAX_FRAME, 0.0);
                let decoded = decoder
                    .decode_float(payload, &mut out[start..], false)
                    .unwrap_or(0);
                out.truncate(start + decoded);
            }
        }
    }
}
