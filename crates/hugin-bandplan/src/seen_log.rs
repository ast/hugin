use crate::UtcTime;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Signals closer than this are the same place in the log, in Hz.
const CELL_HZ: f64 = 500.0;

/// One place where a signal has been seen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Seen {
    /// The place, in Hz.
    freq: u64,
    /// When a signal was first and last seen there, in seconds since
    /// 1970 UTC.
    first: i64,
    last: i64,
    /// On how many occasions, an hour or more apart.
    times: u32,
}

/// The log as it is kept in its file.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SeenFile {
    #[serde(default, rename = "seen")]
    entries: Vec<Seen>,
}

/// Where signals have been seen before: what makes a signal that was not
/// there yesterday stand out today. Kept in a file the program writes.
#[derive(Debug, Clone, PartialEq)]
pub struct SeenLog {
    path: PathBuf,
    /// By place, in units of `CELL_HZ`.
    entries: BTreeMap<u64, Seen>,
    /// When this log was opened: what was first seen since is new.
    opened: i64,
    changed: bool,
}

fn cell(freq_hz: f64) -> u64 {
    (freq_hz.max(0.0) / CELL_HZ).round() as u64
}

impl SeenLog {
    /// Reads the log. A missing file is an empty log; one that cannot be
    /// read is an empty log and a complaint, and is not written over.
    pub fn load(path: &Path, now: UtcTime) -> (Self, Option<String>) {
        let mut log = SeenLog {
            path: path.to_path_buf(),
            entries: BTreeMap::new(),
            opened: now.0,
            changed: false,
        };
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return (log, None),
            Err(err) => return (log, Some(format!("{}: {err}", path.display()))),
        };
        match toml::from_str::<SeenFile>(&text) {
            Ok(file) => {
                log.entries = file
                    .entries
                    .into_iter()
                    .map(|seen| (cell(seen.freq as f64), seen))
                    .collect();
                (log, None)
            }
            Err(err) => (log, Some(format!("{}: {err}", path.display()))),
        }
    }

    /// Places in the log.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Whether a signal at a frequency is new: never seen there before
    /// this log was opened.
    pub fn is_new(&self, freq_hz: f64) -> bool {
        self.entries
            .get(&cell(freq_hz))
            .is_none_or(|seen| seen.first >= self.opened)
    }

    /// Notes that a signal is there now. A signal that stays is noted
    /// once a minute at most, and counted once an hour.
    pub fn note(&mut self, freq_hz: f64, now: UtcTime) {
        let place = cell(freq_hz);
        match self.entries.get_mut(&place) {
            None => {
                self.entries.insert(
                    place,
                    Seen {
                        freq: (place as f64 * CELL_HZ) as u64,
                        first: now.0,
                        last: now.0,
                        times: 1,
                    },
                );
                self.changed = true;
            }
            Some(seen) if now.0 - seen.last >= 60 => {
                if now.0 - seen.last >= 3600 {
                    seen.times += 1;
                }
                seen.last = now.0;
                self.changed = true;
            }
            Some(_) => {}
        }
    }

    /// Writes the log, if there is something new to write.
    pub fn save(&mut self) -> std::io::Result<()> {
        if !self.changed {
            return Ok(());
        }
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let file = SeenFile {
            entries: self.entries.values().copied().collect(),
        };
        // Nothing in the log is beyond what TOML holds.
        let text = toml::to_string(&file).unwrap_or_default();
        std::fs::write(&self.path, text)?;
        self.changed = false;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: UtcTime = UtcTime(1_797_249_600);

    #[test]
    fn what_was_seen_in_an_earlier_run_is_not_new() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hugin").join("seen.toml");
        let (mut log, problem) = SeenLog::load(&path, NOW);
        assert_eq!(problem, None);
        assert!(log.is_empty());
        assert!(log.is_new(7_050_000.0));

        log.note(7_050_000.0, NOW.plus(5));
        // New for as long as this run lasts.
        assert!(log.is_new(7_050_000.0));
        // The same place, a little off.
        log.note(7_050_120.0, NOW.plus(6));
        assert_eq!(log.len(), 1);
        log.note(7_051_000.0, NOW.plus(7));
        assert_eq!(log.len(), 2);
        log.save().unwrap();

        let (mut later, problem) = SeenLog::load(&path, NOW.plus(86_400));
        assert_eq!(problem, None);
        assert_eq!(later.len(), 2);
        assert!(!later.is_new(7_050_000.0));
        assert!(!later.is_new(7_049_800.0));
        assert!(later.is_new(7_060_000.0));
        // Seen again a day on: another occasion.
        later.note(7_050_000.0, NOW.plus(86_400 + 10));
        later.save().unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("freq = 7050000"), "{text}");
        assert!(text.contains("times = 2"), "{text}");
    }

    #[test]
    fn nothing_new_is_nothing_to_write() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("seen.toml");
        let (mut log, _) = SeenLog::load(&path, NOW);
        log.save().unwrap();
        assert!(!path.exists());
        log.note(7_050_000.0, NOW);
        log.save().unwrap();
        let written = std::fs::metadata(&path).unwrap().modified().unwrap();
        // The same signal a second later changes nothing worth writing.
        log.note(7_050_000.0, NOW.plus(1));
        log.save().unwrap();
        assert_eq!(
            std::fs::metadata(&path).unwrap().modified().unwrap(),
            written
        );
    }

    #[test]
    fn a_broken_log_is_an_empty_one_and_a_complaint() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("seen.toml");
        std::fs::write(&path, "seen = 3").unwrap();
        let (log, problem) = SeenLog::load(&path, NOW);
        assert!(log.is_empty());
        assert!(problem.unwrap().contains("seen.toml"));
    }
}
