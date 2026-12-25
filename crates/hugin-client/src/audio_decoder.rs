use hugin_proto::AudioCodec;

/// Turns the payload of audio frames back into samples.
pub enum AudioDecoder {
    Pcm16,
    Opus(opus::Decoder),
}

impl AudioDecoder {
    /// Samples per second of everything the engine sends.
    pub const SAMPLE_RATE: u32 = crate::pcm::SAMPLE_RATE;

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

    /// Forgets what came before, as is due when frames were lost or a new
    /// stream begins: an Opus decoder otherwise carries the old signal
    /// into the first frames of the new one.
    pub fn reset(&mut self) {
        if let AudioDecoder::Opus(decoder) = self {
            // Cannot fail for a decoder that was created successfully.
            let _ = decoder.reset_state();
        }
    }

    /// Appends the decoded samples of one frame to `out`. A frame that
    /// cannot be decoded adds nothing.
    /// One packet's worth of samples: 20 ms.
    const PACKET: usize = Self::SAMPLE_RATE as usize / 50;

    /// Appends 20 ms in place of a packet that did not come: for Opus
    /// what the decoder expects from what went before, for PCM silence.
    pub fn conceal(&mut self, out: &mut Vec<f32>) {
        self.fill_in(&[], false, out);
    }

    /// Appends 20 ms in place of the packet lost just before `next`,
    /// from what `next` carries of it if it carries anything, and
    /// otherwise as `conceal` does. `next` itself is still to be decoded.
    pub fn recover(&mut self, next: &[u8], out: &mut Vec<f32>) {
        self.fill_in(next, true, out);
    }

    fn fill_in(&mut self, packet: &[u8], fec: bool, out: &mut Vec<f32>) {
        let start = out.len();
        out.resize(start + Self::PACKET, 0.0);
        if let AudioDecoder::Opus(decoder) = self {
            let made = decoder.decode_float(packet, &mut out[start..], fec);
            if made.ok() != Some(Self::PACKET) {
                out[start..].fill(0.0);
            }
        }
    }

    pub fn decode(&mut self, payload: &[u8], out: &mut Vec<f32>) {
        match self {
            AudioDecoder::Pcm16 => crate::pcm::decode_pcm16(payload, out),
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

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: usize = 960;

    fn encoded(encoder: &mut opus::Encoder, samples: &[f32]) -> Vec<u8> {
        encoder.encode_vec_float(samples, 4000).expect("encodes")
    }

    fn encoder() -> opus::Encoder {
        opus::Encoder::new(
            AudioDecoder::SAMPLE_RATE,
            opus::Channels::Mono,
            opus::Application::Audio,
        )
        .expect("an encoder")
    }

    #[test]
    fn a_reset_decoder_plays_a_new_stream_as_a_new_decoder_would() {
        let codec = AudioCodec::Opus { bitrate: 32_000 };
        let tone: Vec<f32> = (0..FRAME).map(|n| (n as f32 * 0.13).sin() * 0.8).collect();
        let mut old_stream = encoder();
        let old: Vec<Vec<u8>> = (0..10).map(|_| encoded(&mut old_stream, &tone)).collect();
        // The first frame of another stream, from an encoder of its own.
        let quiet: Vec<f32> = (0..FRAME).map(|n| (n as f32 * 0.02).sin() * 0.01).collect();
        let first = encoded(&mut encoder(), &quiet);

        let mut fresh = Vec::new();
        AudioDecoder::new(codec).unwrap().decode(&first, &mut fresh);
        assert_eq!(fresh.len(), FRAME);

        let after_old = |reset: bool| {
            let mut decoder = AudioDecoder::new(codec).unwrap();
            let mut out = Vec::new();
            for frame in &old {
                decoder.decode(frame, &mut out);
            }
            if reset {
                decoder.reset();
            }
            out.clear();
            decoder.decode(&first, &mut out);
            out
        };
        assert_eq!(after_old(true), fresh);
        assert_ne!(after_old(false), fresh, "the test would not notice");
    }

    #[test]
    fn a_lost_packet_is_made_up_from_what_went_before() {
        let codec = AudioCodec::Opus { bitrate: 32_000 };
        let mut stream = encoder();
        let mut decoder = AudioDecoder::new(codec).unwrap();
        let mut out = Vec::new();
        let mut phase = 0.0f32;
        for _ in 0..10 {
            let tone: Vec<f32> = (0..FRAME)
                .map(|_| {
                    phase += 0.13;
                    phase.sin() * 0.5
                })
                .collect();
            out.clear();
            decoder.decode(&encoded(&mut stream, &tone), &mut out);
        }
        out.clear();
        decoder.conceal(&mut out);
        assert_eq!(out.len(), FRAME);
        // Not silence: the tone goes on.
        let rms = (out.iter().map(|x| x * x).sum::<f32>() / FRAME as f32).sqrt();
        assert!(rms > 0.1, "{rms}");
    }

    #[test]
    fn pcm_has_nothing_to_make_a_lost_packet_from() {
        let mut decoder = AudioDecoder::new(AudioCodec::Pcm16).unwrap();
        let mut out = vec![0.3];
        decoder.conceal(&mut out);
        assert_eq!(out.len(), 1 + FRAME);
        assert!(out[1..].iter().all(|&sample| sample == 0.0));
    }
}
