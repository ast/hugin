//! The signals the engine finds, as the client shows them: each with
//! what is known of it.

use hugin_bandplan::{Plan, SeenLog, UtcTime};
use hugin_proto::Signal;

/// How far beside a signal a known frequency may lie and still be taken
/// for it, in Hz: a sideband signal lies beside its dial frequency.
const NEARBY_HZ: f64 = 300.0;

/// What is known of a signal that was found.
#[derive(Debug, Clone, PartialEq)]
pub enum Familiar {
    /// The band plan has a station there that is on the air: its name.
    Known(String),
    /// Nothing is known of it, but a signal has been seen there before.
    Seen,
    /// Nothing is known of it and nothing has been seen there before
    /// this run of the program.
    New,
}

/// A signal the engine found, with what is known of it.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub lo_hz: f64,
    pub hi_hz: f64,
    /// Where it is strongest: the frequency to tune to for a look.
    pub peak_hz: f64,
    pub peak_dbfs: f32,
    pub what: Familiar,
}

impl Found {
    pub fn contains(&self, freq_hz: f64) -> bool {
        (self.lo_hz..=self.hi_hz).contains(&freq_hz)
    }

    /// Its width as it is read: "400 Hz", "2.4 kHz".
    pub fn width(&self) -> String {
        let hz = self.hi_hz - self.lo_hz;
        if hz < 1000.0 {
            format!("{hz:.0} Hz")
        } else {
            format!("{:.1} kHz", hz / 1e3)
        }
    }

    /// What is known of it, in words.
    pub fn words(&self) -> &str {
        match &self.what {
            Familiar::Known(name) => name,
            Familiar::Seen => "seen before",
            Familiar::New => "not seen before",
        }
    }

    /// Whether the band plan has nothing to say of it.
    pub fn unknown(&self) -> bool {
        !matches!(self.what, Familiar::Known(_))
    }
}

/// The signals with what the band plan and the log of earlier signals
/// know of each, at a moment.
pub fn classify(signals: &[Signal], plan: &Plan, seen: &SeenLog, now: UtcTime) -> Vec<Found> {
    signals
        .iter()
        .map(|signal| {
            let nearest = plan
                .on_air(signal.lo_hz - NEARBY_HZ, signal.hi_hz + NEARBY_HZ, now)
                .into_iter()
                .min_by(|a, b| {
                    (a.freq_hz - signal.peak_hz)
                        .abs()
                        .total_cmp(&(b.freq_hz - signal.peak_hz).abs())
                });
            let what = match nearest {
                Some(station) => Familiar::Known(station.name),
                None if seen.is_new(signal.peak_hz) => Familiar::New,
                None => Familiar::Seen,
            };
            Found {
                lo_hz: signal.lo_hz,
                hi_hz: signal.hi_hz,
                peak_hz: signal.peak_hz,
                peak_dbfs: signal.peak_dbfs,
                what,
            }
        })
        .collect()
}

/// The signal `steps` on from a frequency among those `wanted`, by where
/// each is strongest; as far as there are any.
pub fn stepped(
    found: &[Found],
    from_hz: f64,
    steps: i32,
    wanted: impl Fn(&Found) -> bool,
) -> Option<&Found> {
    let mut candidates: Vec<&Found> = found.iter().filter(|found| wanted(found)).collect();
    candidates.sort_by(|a, b| a.peak_hz.total_cmp(&b.peak_hz));
    // A signal the channel sits on is where it is, not the next one.
    let above = candidates.partition_point(|found| found.peak_hz <= from_hz + 1.0);
    let below = candidates.partition_point(|found| found.peak_hz < from_hz - 1.0);
    // Further than there are signals is the last of them that way; with
    // none that way, nowhere.
    let index = if steps > 0 && above < candidates.len() {
        (above + steps as usize - 1).min(candidates.len() - 1)
    } else if steps < 0 && below > 0 {
        below.saturating_sub(steps.unsigned_abs() as usize)
    } else {
        return None;
    };
    candidates.get(index).copied()
}

#[cfg(test)]
mod tests {
    use super::*;
    use hugin_bandplan::PlanFile;

    const NOW: UtcTime = UtcTime(1_797_249_600);

    fn signal(lo_hz: f64, hi_hz: f64, peak_hz: f64) -> Signal {
        Signal {
            lo_hz,
            hi_hz,
            peak_hz,
            peak_dbfs: -60.0,
            snr_db: 30.0,
        }
    }

    #[test]
    fn signals_are_told_by_what_is_known_of_them() {
        let plan = Plan::from_files([PlanFile::parse(
            r#"
            station = [
              { freq = 7_074_000, name = "FT8" },
              { freq = 7_100_000, name = "Evening", schedule = { time = "1800-2000" } },
            ]
            "#,
        )
        .unwrap()]);
        // A signal was seen at 7.050 MHz yesterday.
        let seen = seen_yesterday(7_050_000.0);

        let signals = [
            // Upper sideband beside its dial frequency.
            signal(7_074_200.0, 7_076_800.0, 7_075_300.0),
            signal(7_049_900.0, 7_050_100.0, 7_050_000.0),
            signal(7_060_000.0, 7_060_200.0, 7_060_100.0),
            // Where a station will be tonight, but is not now.
            signal(7_099_900.0, 7_100_100.0, 7_100_000.0),
        ];
        let found = classify(&signals, &plan, &seen, NOW);
        let what: Vec<&str> = found.iter().map(Found::words).collect();
        assert_eq!(
            what,
            ["FT8", "seen before", "not seen before", "not seen before"]
        );
        assert!(!found[0].unknown() && found[1].unknown() && found[2].unknown());
        assert_eq!(found[0].width(), "2.6 kHz");
        assert_eq!(found[1].width(), "200 Hz");
        assert!(found[1].contains(7_050_050.0) && !found[1].contains(7_051_000.0));
    }

    /// The log of a program started now that saw a signal a day ago.
    fn seen_yesterday(freq_hz: f64) -> SeenLog {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("seen.toml");
        let (mut yesterday, _) = SeenLog::load(&path, NOW.plus(-86_400));
        yesterday.note(freq_hz, NOW.plus(-86_400));
        yesterday.save().unwrap();
        SeenLog::load(&path, NOW).0
    }

    #[test]
    fn stepping_goes_through_the_signals_that_are_wanted() {
        let found: Vec<Found> = [7_010_000.0, 7_020_000.0, 7_030_000.0, 7_040_000.0]
            .into_iter()
            .enumerate()
            .map(|(index, peak_hz)| Found {
                lo_hz: peak_hz - 100.0,
                hi_hz: peak_hz + 100.0,
                peak_hz,
                peak_dbfs: -60.0,
                what: if index == 1 {
                    Familiar::Known("known".into())
                } else {
                    Familiar::New
                },
            })
            .collect();
        let to = |from_hz: f64, steps: i32, unknown_only: bool| {
            stepped(&found, from_hz, steps, |found| {
                !unknown_only || found.unknown()
            })
            .map(|found| found.peak_hz)
        };
        assert_eq!(to(7_015_000.0, 1, false), Some(7_020_000.0));
        assert_eq!(to(7_015_000.0, -1, false), Some(7_010_000.0));
        assert_eq!(to(7_020_000.0, 1, false), Some(7_030_000.0));
        assert_eq!(to(7_020_000.0, -1, false), Some(7_010_000.0));
        assert_eq!(to(7_015_000.0, 2, false), Some(7_030_000.0));
        // Past the last there is the last; on it, nothing further.
        assert_eq!(to(7_015_000.0, 9, false), Some(7_040_000.0));
        assert_eq!(to(7_040_000.0, 1, false), None);
        assert_eq!(to(7_010_000.0, -1, false), None);
        // The known one is stepped over.
        assert_eq!(to(7_015_000.0, 1, true), Some(7_030_000.0));
        assert_eq!(to(7_000_000.0, 0, false), None);
        // Never the other way.
        assert_eq!(to(7_045_000.0, 1, false), None);
        assert_eq!(to(7_005_000.0, -1, false), None);
        assert_eq!(to(7_005_000.0, 1, false), Some(7_010_000.0));
        assert_eq!(stepped(&[], 7e6, 1, |_| true), None);
    }
}
