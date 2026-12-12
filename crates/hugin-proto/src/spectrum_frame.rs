use crate::{ProtoError, Traces};
use bytes::{Buf, BufMut, Bytes, BytesMut};

/// Payload of a `MediaKind::Spectrum` frame: one row of a subscription's
/// viewport, covering `dur_us` of signal.
///
/// Levels are one byte per bin: 0 means "no data" (the bin lies outside the
/// receiver's passband), 1..=255 are `DB_FLOOR + (value - 1) * DB_STEP` dBFS.
#[derive(Debug, Clone, PartialEq)]
pub struct SpectrumFrame {
    /// Absolute frequency of the left edge of the first bin, in Hz.
    pub f_lo: f64,
    /// Absolute frequency of the right edge of the last bin, in Hz.
    pub f_hi: f64,
    /// How much signal this row summarises, in microseconds. Longer than the
    /// engine's row interval when rows were merged for a slow client.
    pub dur_us: u32,
    pub traces: Traces,
    pub bins: u16,
    /// `bins` bytes per selected trace, in the order max, avg, min.
    pub data: Bytes,
}

impl SpectrumFrame {
    pub const DB_FLOOR: f32 = -180.0;
    pub const DB_STEP: f32 = 0.75;
    pub const NO_DATA: u8 = 0;

    const HEADER_LEN: usize = 24;

    /// Maps a level in dBFS to a byte. NaN means "no data".
    pub fn quantize(db: f32) -> u8 {
        if db.is_nan() {
            return Self::NO_DATA;
        }
        let steps = ((db - Self::DB_FLOOR) / Self::DB_STEP).round();
        steps.clamp(0.0, 254.0) as u8 + 1
    }

    /// The level in dBFS a byte stands for, or `None` for "no data".
    pub fn dequantize(value: u8) -> Option<f32> {
        (value != Self::NO_DATA).then(|| Self::DB_FLOOR + (value - 1) as f32 * Self::DB_STEP)
    }

    /// The bytes of the `index`-th selected trace.
    pub fn trace(&self, index: usize) -> &[u8] {
        let bins = self.bins as usize;
        &self.data[index * bins..(index + 1) * bins]
    }

    pub fn encode(&self) -> Bytes {
        let mut out = BytesMut::with_capacity(Self::HEADER_LEN + self.data.len());
        out.put_f64_le(self.f_lo);
        out.put_f64_le(self.f_hi);
        out.put_u32_le(self.dur_us);
        out.put_u8(
            self.traces.max as u8 | (self.traces.avg as u8) << 1 | (self.traces.min as u8) << 2,
        );
        out.put_u8(0);
        out.put_u16_le(self.bins);
        out.put_slice(&self.data);
        out.freeze()
    }

    pub fn decode(mut payload: Bytes) -> Result<SpectrumFrame, ProtoError> {
        if payload.len() < Self::HEADER_LEN {
            return Err(ProtoError::BadSpectrumFrame);
        }
        let f_lo = payload.get_f64_le();
        let f_hi = payload.get_f64_le();
        let dur_us = payload.get_u32_le();
        let bits = payload.get_u8();
        payload.advance(1);
        let bins = payload.get_u16_le();
        let traces = Traces {
            max: bits & 1 != 0,
            avg: bits & 2 != 0,
            min: bits & 4 != 0,
        };
        if payload.len() != bins as usize * traces.count() {
            return Err(ProtoError::BadSpectrumFrame);
        }
        Ok(SpectrumFrame {
            f_lo,
            f_hi,
            dur_us,
            traces,
            bins,
            data: payload,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quantisation_round_trips_within_half_a_step() {
        for db in [-180.0, -179.7, -100.0, -33.3, -0.1, 0.0, 9.0] {
            let back = SpectrumFrame::dequantize(SpectrumFrame::quantize(db)).unwrap();
            assert!(
                (back - db).abs() <= SpectrumFrame::DB_STEP / 2.0 + 1e-4,
                "{db} came back as {back}"
            );
        }
    }

    #[test]
    fn quantisation_limits() {
        assert_eq!(SpectrumFrame::quantize(f32::NAN), SpectrumFrame::NO_DATA);
        assert_eq!(SpectrumFrame::dequantize(SpectrumFrame::NO_DATA), None);
        // Silence and overload saturate instead of becoming "no data".
        assert_eq!(SpectrumFrame::quantize(f32::NEG_INFINITY), 1);
        assert_eq!(SpectrumFrame::quantize(-300.0), 1);
        assert_eq!(SpectrumFrame::quantize(50.0), 255);
        assert!(SpectrumFrame::dequantize(255).unwrap() > 0.0);
    }

    #[test]
    fn encode_decode() {
        let frame = SpectrumFrame {
            f_lo: 7_000_000.0,
            f_hi: 7_200_000.0,
            dur_us: 50_000,
            traces: Traces {
                max: true,
                avg: false,
                min: true,
            },
            bins: 3,
            data: Bytes::from_static(&[10, 20, 30, 1, 2, 3]),
        };
        let decoded = SpectrumFrame::decode(frame.encode()).unwrap();
        assert_eq!(decoded, frame);
        assert_eq!(decoded.trace(0), &[10, 20, 30]);
        assert_eq!(decoded.trace(1), &[1, 2, 3]);
    }

    #[test]
    fn malformed_payloads_are_refused() {
        let good = SpectrumFrame {
            f_lo: 0.0,
            f_hi: 1.0,
            dur_us: 1,
            traces: Traces::MAX,
            bins: 4,
            data: Bytes::from_static(&[1, 2, 3, 4]),
        }
        .encode();
        assert!(SpectrumFrame::decode(good.slice(..10)).is_err());
        assert!(SpectrumFrame::decode(good.slice(..good.len() - 1)).is_err());
    }
}
