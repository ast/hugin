use crate::{Kind, PlanFile, Station};
use std::path::{Path, PathBuf};

/// Frequencies closer than this are the same bookmark.
const SAME_HZ: f64 = 0.5;

/// The user's bookmarks: the one band plan file the program writes.
#[derive(Clone, Debug, PartialEq)]
pub struct Bookmarks {
    path: PathBuf,
    stations: Vec<Station>,
}

impl Bookmarks {
    /// Reads the file. A missing file is no bookmarks; a file that cannot
    /// be read is no bookmarks and a complaint.
    pub fn load(path: &Path) -> (Self, Option<String>) {
        let mut bookmarks = Self {
            path: path.to_path_buf(),
            stations: Vec::new(),
        };
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return (bookmarks, None),
            Err(err) => return (bookmarks, Some(format!("{}: {err}", path.display()))),
        };
        match PlanFile::parse(&text) {
            Ok(file) => {
                bookmarks.stations = file.sound().stations;
                for station in &mut bookmarks.stations {
                    station.kind = Kind::Bookmark;
                }
                bookmarks.sort();
                (bookmarks, None)
            }
            Err(err) => (bookmarks, Some(format!("{}: {err}", path.display()))),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn stations(&self) -> &[Station] {
        &self.stations
    }

    /// The bookmark at a frequency.
    pub fn at(&self, freq_hz: f64) -> Option<&Station> {
        self.stations
            .iter()
            .find(|station| (station.freq_hz - freq_hz).abs() < SAME_HZ)
    }

    /// Adds a bookmark, in place of one already at its frequency.
    pub fn add(&mut self, mut station: Station) {
        station.kind = Kind::Bookmark;
        self.remove(station.freq_hz);
        self.stations.push(station);
        self.sort();
    }

    /// Removes the bookmark at a frequency; whether there was one.
    pub fn remove(&mut self, freq_hz: f64) -> bool {
        let before = self.stations.len();
        self.stations
            .retain(|station| (station.freq_hz - freq_hz).abs() >= SAME_HZ);
        self.stations.len() != before
    }

    pub fn save(&self) -> std::io::Result<()> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let file = PlanFile {
            name: "Bookmarks".to_string(),
            stations: self.stations.clone(),
            ..PlanFile::default()
        };
        std::fs::write(&self.path, file.to_toml())
    }

    fn sort(&mut self) {
        self.stations
            .sort_by(|a, b| a.freq_hz.total_cmp(&b.freq_hz));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn station(freq_hz: f64, name: &str) -> Station {
        Station {
            freq_hz,
            name: name.to_string(),
            mode: Some("usb".to_string()),
            kind: Kind::Other,
            note: String::new(),
            schedule: None,
        }
    }

    #[test]
    fn bookmarks_come_back_as_they_were_saved() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hugin").join("bookmarks.toml");
        let (mut bookmarks, problem) = Bookmarks::load(&path);
        assert_eq!(problem, None);
        assert!(bookmarks.stations().is_empty());

        bookmarks.add(station(14_230_000.0, "SSTV"));
        bookmarks.add(station(7_100_000.0, "Net"));
        bookmarks.save().unwrap();

        let (read, problem) = Bookmarks::load(&path);
        assert_eq!(problem, None);
        assert_eq!(read, bookmarks);
        assert_eq!(read.stations()[0].name, "Net");
        assert!(read.stations().iter().all(|s| s.kind == Kind::Bookmark));
    }

    #[test]
    fn one_frequency_holds_one_bookmark() {
        let (mut bookmarks, _) = Bookmarks::load(Path::new("/nonexistent/bookmarks.toml"));
        bookmarks.add(station(7_100_000.0, "first"));
        bookmarks.add(station(7_100_000.2, "second"));
        assert_eq!(bookmarks.stations().len(), 1);
        assert_eq!(bookmarks.at(7_100_000.0).unwrap().name, "second");
        assert!(bookmarks.remove(7_100_000.0));
        assert!(!bookmarks.remove(7_100_000.0));
    }

    #[test]
    fn a_broken_file_is_no_bookmarks_and_a_complaint() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bookmarks.toml");
        std::fs::write(&path, "[[station]]\nfreq = \"high\"\n").unwrap();
        let (bookmarks, problem) = Bookmarks::load(&path);
        assert!(bookmarks.stations().is_empty());
        assert!(problem.unwrap().contains("bookmarks.toml"));
    }
}
