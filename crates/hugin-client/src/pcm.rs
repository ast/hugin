//! The uncompressed audio format of the protocol, and files of it.

use std::path::Path;

/// Samples per second of all audio the engine sends.
pub const SAMPLE_RATE: u32 = 48_000;

/// Appends the samples of a PCM16 audio frame to `out`: 16-bit
/// little-endian, mono, scaled to ±1.
pub fn decode_pcm16(payload: &[u8], out: &mut Vec<f32>) {
    out.extend(
        payload
            .as_chunks::<2>()
            .0
            .iter()
            .map(|bytes| i16::from_le_bytes(*bytes) as f32 / 32768.0),
    );
}

/// Writes PCM16 audio as the engine sends it to a WAV file: 48 kHz, 16-bit,
/// mono.
pub fn write_wav(path: &Path, pcm: &[u8]) -> std::io::Result<()> {
    let mut file = Vec::with_capacity(44 + pcm.len());
    file.extend_from_slice(b"RIFF");
    file.extend_from_slice(&(36 + pcm.len() as u32).to_le_bytes());
    file.extend_from_slice(b"WAVEfmt ");
    file.extend_from_slice(&16u32.to_le_bytes());
    file.extend_from_slice(&1u16.to_le_bytes()); // PCM
    file.extend_from_slice(&1u16.to_le_bytes()); // mono
    file.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    file.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes()); // bytes per second
    file.extend_from_slice(&2u16.to_le_bytes()); // bytes per frame
    file.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    file.extend_from_slice(b"data");
    file.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
    file.extend_from_slice(pcm);
    std::fs::write(path, file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pcm16_is_decoded_to_unit_scale() {
        let mut payload = Vec::new();
        for value in [0i16, 16384, -32768, 32767] {
            payload.extend_from_slice(&value.to_le_bytes());
        }
        // A stray byte at the end is not a sample.
        payload.push(7);
        let mut out = vec![9.0];
        decode_pcm16(&payload, &mut out);
        assert_eq!(out, [9.0, 0.0, 0.5, -1.0, 32767.0 / 32768.0]);
    }

    #[test]
    fn wav_files_have_a_header_and_the_samples() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("tone.wav");
        let pcm = [1u8, 2, 3, 4];
        write_wav(&path, &pcm).unwrap();
        let file = std::fs::read(&path).unwrap();
        assert_eq!(file.len(), 48);
        assert_eq!(&file[..4], b"RIFF");
        assert_eq!(&file[8..12], b"WAVE");
        assert_eq!(u32::from_le_bytes(file[24..28].try_into().unwrap()), 48_000);
        assert_eq!(&file[44..], &pcm);
    }
}
