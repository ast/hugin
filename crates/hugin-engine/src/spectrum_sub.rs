use crate::SpectrumRow;
use bytes::Bytes;
use hugin_dsp::spectrum::Viewport;
use hugin_proto::{
    Frame, MediaHeader, MediaKind, SpectrumFrame, SpectrumSource, StreamSpec, SubInfo, Traces,
};
use hugin_types::StreamTime;

const MAX_BINS: u16 = 4096;

/// No receiver reaches a terahertz. Edges beyond it are refused: with
/// numbers large enough the width of the range is no longer a number, and
/// every column would be reduced from the whole of every row.
const MAX_HZ: f64 = 1e12;

/// One client's spectrum subscription: reduces full-resolution rows to the
/// client's viewport and frame rate.
#[derive(Debug)]
pub(crate) struct SpectrumSub {
    viewport: Viewport,
    traces: Traces,
    /// Signal time one output frame must cover, in microseconds.
    interval_us: u64,
    /// Start of the rows accumulated so far.
    t_start: Option<StreamTime>,
    accumulated_us: u64,
    discontinuity: bool,
}

impl SpectrumSub {
    /// Checks a subscription request and reports what will be delivered.
    pub(crate) fn new(spec: &StreamSpec) -> Result<(SpectrumSub, SubInfo), String> {
        let StreamSpec::Spectrum {
            source,
            f_lo,
            f_hi,
            bins,
            max_fps,
            traces,
        } = *spec
        else {
            return Err("not a spectrum subscription".into());
        };
        if source != SpectrumSource::Wideband {
            return Err("channel spectrum is not implemented yet".into());
        }
        if !(f_lo.abs() <= MAX_HZ && f_hi.abs() <= MAX_HZ && f_hi > f_lo) {
            return Err(format!("invalid frequency range {f_lo}..{f_hi} Hz"));
        }
        if bins == 0 || bins > MAX_BINS {
            return Err(format!("bins must be between 1 and {MAX_BINS}"));
        }
        if max_fps == 0 {
            return Err("max_fps must be at least 1".into());
        }
        if traces.count() == 0 {
            return Err("at least one trace must be selected".into());
        }
        let sub = SpectrumSub {
            viewport: Viewport::with_traces(
                f_lo,
                f_hi,
                bins as usize,
                traces.max,
                traces.avg,
                traces.min,
            ),
            traces,
            // A little under the nominal interval, so that rows arriving at
            // exactly the requested rate are each sent.
            interval_us: 990_000 / max_fps as u64,
            t_start: None,
            accumulated_us: 0,
            discontinuity: false,
        };
        Ok((sub, SubInfo::Spectrum { f_lo, f_hi, bins }))
    }

    /// Accumulates a row. Returns a frame to send once enough signal time
    /// has been gathered for the subscription's frame rate.
    pub(crate) fn on_row(&mut self, sub: u32, row: &SpectrumRow) -> Option<Frame> {
        self.viewport
            .add(row.center_hz, row.sample_rate, &row.power);
        self.t_start.get_or_insert(row.t);
        self.accumulated_us += row.dur_us as u64;
        self.discontinuity |= row.discontinuity;
        if self.accumulated_us < self.interval_us {
            return None;
        }

        let bins = self.viewport.bins();
        let mut data = Vec::with_capacity(bins * self.traces.count());
        if self.traces.max {
            data.extend(self.viewport.max_db().map(SpectrumFrame::quantize));
        }
        if self.traces.avg {
            data.extend(self.viewport.avg_db().map(SpectrumFrame::quantize));
        }
        if self.traces.min {
            data.extend(self.viewport.min_db().map(SpectrumFrame::quantize));
        }
        let payload = SpectrumFrame {
            f_lo: self.viewport.f_lo(),
            f_hi: self.viewport.f_hi(),
            dur_us: self.accumulated_us.min(u32::MAX as u64) as u32,
            traces: self.traces,
            bins: bins as u16,
            data: Bytes::from(data),
        }
        .encode();
        let header = MediaHeader {
            sub,
            t: self.t_start.take().unwrap_or(row.t),
            flags: if self.discontinuity {
                MediaHeader::FLAG_DISCONTINUITY
            } else {
                0
            },
            kind: MediaKind::Spectrum,
            level: MediaHeader::NO_LEVEL,
        };

        self.viewport.reset();
        self.accumulated_us = 0;
        self.discontinuity = false;
        Some(Frame::Media(header, payload))
    }
}
