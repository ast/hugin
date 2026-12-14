use crate::SpectrumRow;
use hugin_dsp::spectrum::{Detector, DetectorConfig};
use hugin_proto::{ServerMsg, Signal, StreamSpec, SubInfo};
use hugin_types::StreamTime;

/// How far over the noise a signal may be asked to be, in dB.
const THRESHOLD_DB: (f32, f32) = (3.0, 40.0);

/// How often a client may ask to be told, in milliseconds.
const EVERY_MS: (u32, u32) = (200, 60_000);

/// Most signals told of at once: the strongest, if there are more.
const MAX_SIGNALS: usize = 256;

/// One client's subscription to the signals found in the wideband
/// spectrum: gathers full-resolution rows for a while and reports what
/// stands out of the noise in them.
#[derive(Debug)]
pub(crate) struct SignalsSub {
    detector: Detector,
    /// Signal time a report covers, in microseconds.
    interval_us: u64,
    /// Start of the rows gathered so far.
    t_start: Option<StreamTime>,
    gathered_us: u64,
}

impl SignalsSub {
    /// Checks a subscription request and reports what will be delivered.
    pub(crate) fn new(spec: &StreamSpec) -> Result<(SignalsSub, SubInfo), String> {
        let StreamSpec::Signals {
            threshold_db,
            every_ms,
        } = *spec
        else {
            return Err("not a signals subscription".into());
        };
        if !(THRESHOLD_DB.0..=THRESHOLD_DB.1).contains(&threshold_db) {
            return Err(format!(
                "the threshold must be between {} and {} dB",
                THRESHOLD_DB.0, THRESHOLD_DB.1
            ));
        }
        if !(EVERY_MS.0..=EVERY_MS.1).contains(&every_ms) {
            return Err(format!(
                "reports can come every {} to {} ms",
                EVERY_MS.0, EVERY_MS.1
            ));
        }
        let sub = SignalsSub {
            detector: Detector::new(DetectorConfig {
                threshold_db,
                ..DetectorConfig::default()
            }),
            interval_us: every_ms as u64 * 1000,
            t_start: None,
            gathered_us: 0,
        };
        Ok((sub, SubInfo::Signals { every_ms }))
    }

    /// Takes in a row; gives a report when enough signal has been
    /// gathered for one.
    pub(crate) fn on_row(&mut self, sub: u32, row: &SpectrumRow) -> Option<ServerMsg> {
        // What was gathered before a gap or a retune says nothing of now.
        if row.discontinuity {
            self.detector.reset();
            self.t_start = None;
            self.gathered_us = 0;
        }
        self.detector
            .add(&row.power, row.center_hz, row.sample_rate);
        let t = *self.t_start.get_or_insert(row.t);
        self.gathered_us += row.dur_us as u64;
        if self.gathered_us < self.interval_us {
            return None;
        }
        self.t_start = None;
        self.gathered_us = 0;

        let mut signals: Vec<Signal> = self
            .detector
            .detect()
            .into_iter()
            .map(|found| Signal {
                lo_hz: found.lo_hz,
                hi_hz: found.hi_hz,
                peak_hz: found.peak_hz,
                peak_dbfs: found.peak_db,
                snr_db: found.snr_db,
            })
            .collect();
        if signals.len() > MAX_SIGNALS {
            signals.sort_by(|a, b| b.snr_db.total_cmp(&a.snr_db));
            signals.truncate(MAX_SIGNALS);
            signals.sort_by(|a, b| a.lo_hz.total_cmp(&b.lo_hz));
        }
        Some(ServerMsg::Signals { sub, t, signals })
    }
}
