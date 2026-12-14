//! Identifying the signal the channel is on: what is asked about, and
//! what comes of it, without any widget.

use crate::format::format_hz;
use crate::found::Found;
use hugin_sigid::Catalog;

/// Candidates shown.
const MOST: usize = 8;

/// What is to be identified: where it is, and how wide if that is known.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Subject {
    pub freq_hz: f64,
    pub width_hz: Option<f64>,
}

impl Subject {
    /// The signal the channel is on. If the engine found a signal within
    /// what the channel lets through (`passband`, from and to in Hz), it
    /// is that signal, by its middle and its width; if not, all that is
    /// known is where the channel is tuned.
    pub fn of_channel(tuned_hz: f64, passband: (f64, f64), found: &[Found]) -> Subject {
        let overlap = |found: &Found| found.hi_hz.min(passband.1) - found.lo_hz.max(passband.0);
        let heard = found
            .iter()
            .filter(|found| overlap(found) > 0.0 || found.contains(tuned_hz))
            // Of several, the one most of which is heard.
            .max_by(|a, b| overlap(a).total_cmp(&overlap(b)));
        match heard {
            Some(found) => Subject {
                freq_hz: (found.lo_hz + found.hi_hz) / 2.0,
                width_hz: Some(found.hi_hz - found.lo_hz),
            },
            None => Subject {
                freq_hz: tuned_hz,
                width_hz: None,
            },
        }
    }

    /// The subject in words: "7.074050 MHz, 50 Hz wide".
    pub fn words(&self) -> String {
        let at = format_hz(self.freq_hz, 10.0);
        match self.width_hz {
            Some(width) if width < 1000.0 => format!("{at}, {width:.0} Hz wide"),
            Some(width) => format!("{at}, {:.1} kHz wide", width / 1e3),
            None => format!("{at}, width not measured"),
        }
    }
}

/// A kind of signal the subject may be, as it is listed.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub name: String,
    /// What it is: "8-FSK · USB · 50 Hz wide".
    pub summary: String,
    /// Why it is a candidate.
    pub why: String,
    /// Its page on the wiki.
    pub url: String,
    /// How well it fits, 0 to 100: for ranking, not a likelihood.
    pub fit: u8,
}

/// Where an identification stands.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Identified {
    /// Nothing has been asked.
    #[default]
    Idle,
    /// The catalogue is being fetched, which takes a while.
    Fetching,
    /// There is no catalogue, and why.
    Failed(String),
    /// What the subject may be, the best fits first; none if nothing
    /// fits.
    Done { subject: Subject, rows: Vec<Row> },
}

impl Identified {
    /// What the subject may be, by the catalogue.
    pub fn by(catalog: &Catalog, subject: Subject) -> Identified {
        let rows = catalog
            .identify(subject.freq_hz, subject.width_hz, MOST)
            .into_iter()
            .map(|candidate| Row {
                name: candidate.signal.name.clone(),
                summary: candidate.signal.summary(),
                why: candidate.why,
                url: candidate.signal.url.clone(),
                fit: (candidate.score * 100.0).round().clamp(0.0, 100.0) as u8,
            })
            .collect();
        Identified::Done { subject, rows }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::found::Familiar;
    use hugin_sigid::KnownSignal;

    fn found(lo_hz: f64, hi_hz: f64) -> Found {
        Found {
            lo_hz,
            hi_hz,
            peak_hz: (lo_hz + hi_hz) / 2.0,
            peak_dbfs: -60.0,
            what: Familiar::New,
        }
    }

    #[test]
    fn the_subject_is_the_signal_the_channel_lets_through() {
        let signals = [
            found(7_073_000.0, 7_073_400.0),
            found(7_074_300.0, 7_076_900.0),
            found(7_090_000.0, 7_090_200.0),
        ];
        // Upper sideband from 7.074 MHz: the signal beside the dial.
        let usb = (7_074_150.0, 7_076_850.0);
        let subject = Subject::of_channel(7_074_000.0, usb, &signals);
        assert_eq!(subject.freq_hz, 7_075_600.0);
        assert_eq!(subject.width_hz, Some(2_600.0));
        assert_eq!(subject.words(), "7.07560 MHz, 2.6 kHz wide");
        // Tuned onto a carrier that the filter cuts off below: still it.
        let on = Subject::of_channel(7_090_100.0, (7_090_250.0, 7_092_950.0), &signals);
        assert_eq!(on.width_hz, Some(200.0));
        assert_eq!(on.words(), "7.09010 MHz, 200 Hz wide");
        // Nothing found there: only where the channel is.
        let none = Subject::of_channel(7_050_000.0, (7_050_150.0, 7_052_850.0), &signals);
        assert_eq!(none.freq_hz, 7_050_000.0);
        assert_eq!(none.words(), "7.05000 MHz, width not measured");
    }

    #[test]
    fn candidates_come_as_rows_the_best_first() {
        let catalog = Catalog {
            signals: vec![
                KnownSignal {
                    name: "Wide thing".into(),
                    url: "https://example.org/wide".into(),
                    freqs_hz: vec![3e6, 30e6],
                    bandwidths_hz: vec![60.0],
                    modes: vec![],
                    modulations: vec![],
                    locations: vec![],
                },
                KnownSignal {
                    name: "FT8".into(),
                    url: "https://example.org/ft8".into(),
                    freqs_hz: vec![7_074_000.0],
                    bandwidths_hz: vec![50.0],
                    modes: vec!["USB".into()],
                    modulations: vec!["8-FSK".into()],
                    locations: vec![],
                },
            ],
        };
        let subject = Subject {
            freq_hz: 7_074_100.0,
            width_hz: Some(50.0),
        };
        let Identified::Done { rows, .. } = Identified::by(&catalog, subject) else {
            panic!("not done");
        };
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].name, "FT8");
        assert_eq!(rows[0].summary, "8-FSK · USB · 50 Hz wide");
        assert_eq!(rows[0].fit, 100);
        assert!(rows[1].fit < rows[0].fit);
        assert_eq!(rows[1].url, "https://example.org/wide");

        let nowhere = Subject {
            freq_hz: 100_000.0,
            width_hz: None,
        };
        let Identified::Done { rows, .. } = Identified::by(&catalog, nowhere) else {
            panic!("not done");
        };
        assert!(rows.is_empty());
    }
}
