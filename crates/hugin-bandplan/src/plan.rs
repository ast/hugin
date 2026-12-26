use crate::{
    BOOKMARKS_FILE, BUILTIN, Band, Bookmarks, EIBI_DIR, PlanFile, Segment, Station, USER_DIR,
    UtcTime, eibi,
};
use std::collections::BTreeMap;
use std::path::Path;

/// Frequencies closer than this are the same place when stepping.
const SAME_HZ: f64 = 0.5;

/// Everything known about frequencies, from all files together.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    /// By lower edge. Bands may lie over one another.
    bands: Vec<Band>,
    /// By frequency.
    stations: Vec<Station>,
}

impl Plan {
    /// A plan of the given files, later ones laid over earlier ones:
    /// where two say something of the same frequency, the later file's
    /// word comes first.
    pub fn from_files(files: impl IntoIterator<Item = PlanFile>) -> Self {
        let mut plan = Plan::default();
        let files: Vec<PlanFile> = files.into_iter().collect();
        // Both sorts below keep the order of equals.
        for file in files.into_iter().rev() {
            let file = file.sound();
            plan.bands.extend(file.bands);
            plan.stations.extend(file.stations);
        }
        plan.bands.sort_by(|a, b| {
            a.lo_hz
                .total_cmp(&b.lo_hz)
                .then(b.hi_hz.total_cmp(&a.hi_hz))
        });
        plan.stations
            .sort_by(|a, b| a.freq_hz.total_cmp(&b.freq_hz));
        plan
    }

    /// The plan for a region: the built-in files, the fetched schedules
    /// of the season `now` is in, if `cache_dir` has them, the user's own
    /// files in `config_dir/bandplan.d` (one of a built-in file's name
    /// takes its place) and the bookmarks. Problems are told, never fatal.
    pub fn load(
        region: u8,
        config_dir: &Path,
        cache_dir: &Path,
        now: UtcTime,
    ) -> (Self, Vec<String>) {
        let mut problems = Vec::new();
        let mut builtin: BTreeMap<String, String> = BUILTIN
            .iter()
            .map(|(name, text)| (name.to_string(), text.to_string()))
            .collect();
        // The user's own files, laid over the built-in ones whatever
        // their names.
        let mut added = BTreeMap::new();

        let user_dir = config_dir.join(USER_DIR);
        match std::fs::read_dir(&user_dir) {
            Ok(entries) => {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.extension().is_none_or(|ext| ext != "toml") {
                        continue;
                    }
                    let name = entry.file_name().to_string_lossy().into_owned();
                    match std::fs::read_to_string(&path) {
                        Ok(text) => match builtin.get_mut(&name) {
                            Some(replaced) => *replaced = text,
                            None => {
                                added.insert(name, text);
                            }
                        },
                        Err(err) => problems.push(format!("{}: {err}", path.display())),
                    }
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => problems.push(format!("{}: {err}", user_dir.display())),
        }

        let mut files = Vec::new();
        for (name, text) in builtin.iter().chain(&added) {
            match PlanFile::parse(text) {
                Ok(file) => {
                    problems.extend(
                        file.problems()
                            .into_iter()
                            .map(|problem| format!("{name}: {problem}")),
                    );
                    if file.region.is_none_or(|of_file| of_file == region) {
                        files.push(file);
                    }
                }
                Err(err) => problems.push(format!("{name}: {err}")),
            }
        }

        // Who is on the air when, if it has been fetched.
        let schedules = cache_dir.join(EIBI_DIR).join(eibi::file_name(now));
        match std::fs::read(&schedules) {
            Ok(bytes) => {
                let (stations, _) = eibi::parse(&eibi::decode(&bytes));
                files.insert(
                    0,
                    PlanFile {
                        stations,
                        ..PlanFile::default()
                    },
                );
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => problems.push(format!("{}: {err}", schedules.display())),
        }

        let (bookmarks, problem) = Bookmarks::load(&config_dir.join(BOOKMARKS_FILE));
        problems.extend(problem);
        files.push(PlanFile {
            stations: bookmarks.stations().to_vec(),
            ..PlanFile::default()
        });
        (Plan::from_files(files), problems)
    }

    pub fn bands(&self) -> &[Band] {
        &self.bands
    }

    pub fn stations(&self) -> &[Station] {
        &self.stations
    }

    /// The bands that reach into a range, by lower edge.
    pub fn bands_in(&self, lo_hz: f64, hi_hz: f64) -> impl Iterator<Item = &Band> {
        self.bands
            .iter()
            .filter(move |band| band.hi_hz > lo_hz && band.lo_hz < hi_hz)
    }

    /// The stations in a range that are on the air at a moment, each as
    /// it is to be shown then, and each name once on a frequency however
    /// many of its transmissions the schedules list.
    pub fn on_air(&self, lo_hz: f64, hi_hz: f64, now: UtcTime) -> Vec<Station> {
        let mut shown: Vec<Station> = Vec::new();
        for station in self.stations_in(lo_hz, hi_hz) {
            if !station.on_air(now) {
                continue;
            }
            let twice = shown
                .iter()
                .rev()
                .take_while(|earlier| earlier.freq_hz == station.freq_hz)
                .any(|earlier| earlier.name == station.name);
            if !twice {
                shown.push(station.at(now));
            }
        }
        shown
    }

    /// The stations in a range, edges included, by frequency: all that
    /// are known, on the air or not.
    pub fn stations_in(&self, lo_hz: f64, hi_hz: f64) -> &[Station] {
        let first = self.stations.partition_point(|s| s.freq_hz < lo_hz);
        let end = self.stations.partition_point(|s| s.freq_hz <= hi_hz);
        &self.stations[first..end.max(first)]
    }

    /// The band a frequency is in: the narrowest, where several are.
    pub fn band_at(&self, freq_hz: f64) -> Option<&Band> {
        self.bands
            .iter()
            .filter(|band| band.contains(freq_hz))
            .min_by(|a, b| a.width_hz().total_cmp(&b.width_hz()))
    }

    /// The segment of its band a frequency is in.
    pub fn segment_at(&self, freq_hz: f64) -> Option<&Segment> {
        self.band_at(freq_hz)?.segment_at(freq_hz)
    }

    /// The station on the air nearest a frequency, no further off than
    /// `within_hz`.
    pub fn station_near(&self, freq_hz: f64, within_hz: f64, now: UtcTime) -> Option<&Station> {
        self.stations_in(freq_hz - within_hz, freq_hz + within_hz)
            .iter()
            .filter(|station| station.on_air(now))
            .min_by(|a, b| {
                (a.freq_hz - freq_hz)
                    .abs()
                    .total_cmp(&(b.freq_hz - freq_hz).abs())
            })
    }

    /// The band that begins next above a frequency, or next below it:
    /// from inside a band, down leads to its beginning first.
    pub fn next_band(&self, freq_hz: f64, up: bool) -> Option<&Band> {
        if up {
            self.bands
                .iter()
                .find(|band| band.lo_hz > freq_hz + SAME_HZ)
        } else {
            self.bands
                .iter()
                .rev()
                .find(|band| band.lo_hz < freq_hz - SAME_HZ)
        }
    }

    /// The station on the air next above or below a frequency.
    pub fn next_station(&self, freq_hz: f64, up: bool, now: UtcTime) -> Option<&Station> {
        if up {
            let index = self
                .stations
                .partition_point(|s| s.freq_hz <= freq_hz + SAME_HZ);
            self.stations[index..]
                .iter()
                .find(|station| station.on_air(now))
        } else {
            let index = self
                .stations
                .partition_point(|s| s.freq_hz < freq_hz - SAME_HZ);
            self.stations[..index]
                .iter()
                .rev()
                .find(|station| station.on_air(now))
        }
    }

    /// Where a frequency is, in a few words: "40 m · CW". Empty outside
    /// every band.
    pub fn describe(&self, freq_hz: f64) -> String {
        let Some(band) = self.band_at(freq_hz) else {
            return String::new();
        };
        match band.segment_at(freq_hz) {
            Some(segment) => format!("{} · {}", band.name, segment.name),
            None => band.name.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Kind;

    /// A Monday, at noon.
    const NOW: UtcTime = UtcTime(1_797_249_600);

    fn file(text: &str) -> PlanFile {
        PlanFile::parse(text).expect("parses")
    }

    fn small() -> Plan {
        Plan::from_files([file(
            r#"
            [[band]]
            name = "40 m"
            lo = 7_000_000
            hi = 7_200_000
            kind = "amateur"
            [[band.segment]]
            name = "CW"
            lo = 7_000_000
            hi = 7_040_000
            mode = "cw"

            [[band]]
            name = "41 m"
            lo = 7_200_000
            hi = 7_450_000
            kind = "broadcast"

            [[band]]
            name = "HF"
            lo = 3_000_000
            hi = 30_000_000

            [[station]]
            freq = 7_074_000
            name = "FT8"
            mode = "usb"
            kind = "digital"

            [[station]]
            freq = 7_038_600
            name = "WSPR"
            "#,
        )])
    }

    #[test]
    fn the_files_that_come_with_the_program_are_sound() {
        for (name, text) in BUILTIN {
            let file = PlanFile::parse(text).unwrap_or_else(|err| panic!("{name}: {err}"));
            assert_eq!(file.problems(), Vec::<String>::new(), "{name}");
            assert!(!file.name.is_empty(), "{name} has no name");
            assert!(
                !file.bands.is_empty() || !file.stations.is_empty(),
                "{name} is empty"
            );
            for band in &file.bands {
                for pair in band.segments.windows(2) {
                    assert!(
                        pair[0].hi_hz <= pair[1].lo_hz,
                        "{name}: segments of {} overlap or are out of order",
                        band.name
                    );
                }
            }
            for pair in file.bands.windows(2) {
                assert!(
                    pair[0].lo_hz <= pair[1].lo_hz,
                    "{name}: {} comes before {}",
                    pair[0].name,
                    pair[1].name
                );
            }
        }
    }

    #[test]
    fn each_region_has_its_own_forty_metres() {
        let nowhere = Path::new("/nonexistent/hugin");
        let width = |region| {
            let (plan, problems) = Plan::load(region, nowhere, nowhere, NOW);
            assert_eq!(problems, Vec::<String>::new());
            let band = plan.band_at(7_100_000.0).expect("a band at 7.1 MHz");
            assert_eq!(band.name, "40 m");
            assert_eq!(band.kind, Kind::Amateur);
            band.hi_hz
        };
        assert_eq!(width(1), 7_200_000.0);
        assert_eq!(width(2), 7_300_000.0);
    }

    #[test]
    fn the_narrowest_band_is_where_a_frequency_is() {
        let plan = small();
        assert_eq!(plan.band_at(7_010_000.0).unwrap().name, "40 m");
        assert_eq!(plan.band_at(7_200_000.0).unwrap().name, "41 m");
        assert_eq!(plan.band_at(10_000_000.0).unwrap().name, "HF");
        assert!(plan.band_at(1_000_000.0).is_none());
        assert_eq!(plan.describe(7_010_000.0), "40 m · CW");
        assert_eq!(plan.describe(7_100_000.0), "40 m");
        assert_eq!(plan.describe(1_000_000.0), "");
        assert_eq!(plan.segment_at(7_039_999.0).unwrap().name, "CW");
        assert!(plan.segment_at(7_040_000.0).is_none());
    }

    #[test]
    fn ranges_give_what_reaches_into_them() {
        let plan = small();
        let names =
            |lo, hi| -> Vec<&str> { plan.bands_in(lo, hi).map(|b| b.name.as_str()).collect() };
        assert_eq!(names(7_150_000.0, 7_250_000.0), ["HF", "40 m", "41 m"]);
        assert_eq!(names(7_200_000.0, 7_250_000.0), ["HF", "41 m"]);
        assert!(names(0.0, 3_000_000.0).is_empty());

        let stations = plan.stations_in(7_038_600.0, 7_074_000.0);
        assert_eq!(stations.len(), 2);
        assert_eq!(stations[0].name, "WSPR");
        assert!(plan.stations_in(7_040_000.0, 7_070_000.0).is_empty());
        assert!(plan.stations_in(8_000_000.0, 7_000_000.0).is_empty());
    }

    #[test]
    fn stepping_goes_to_the_next_band_and_station() {
        let plan = small();
        assert_eq!(plan.next_band(7_100_000.0, true).unwrap().name, "41 m");
        assert_eq!(plan.next_band(7_100_000.0, false).unwrap().name, "40 m");
        assert_eq!(plan.next_band(7_000_000.0, false).unwrap().name, "HF");
        assert!(plan.next_band(3_000_000.0, false).is_none());
        assert!(plan.next_band(7_200_000.0, true).is_none());

        assert_eq!(
            plan.next_station(7_000_000.0, true, NOW).unwrap().name,
            "WSPR"
        );
        assert_eq!(
            plan.next_station(7_038_600.0, true, NOW).unwrap().name,
            "FT8"
        );
        assert!(plan.next_station(7_074_000.0, true, NOW).is_none());
        assert_eq!(
            plan.next_station(7_074_000.0, false, NOW).unwrap().name,
            "WSPR"
        );
        assert!(plan.next_station(7_038_600.0, false, NOW).is_none());

        assert_eq!(
            plan.station_near(7_074_300.0, 500.0, NOW).unwrap().name,
            "FT8"
        );
        assert!(plan.station_near(7_075_000.0, 500.0, NOW).is_none());
    }

    #[test]
    fn the_users_file_takes_the_place_of_one_that_came_with_the_program() {
        let dir = tempfile::tempdir().unwrap();
        let user = dir.path().join(USER_DIR);
        std::fs::create_dir_all(&user).unwrap();
        std::fs::write(
            user.join("amateur-r1.toml"),
            "name = \"mine\"\nregion = 1\n[[band]]\nname = \"my 40\"\nlo = 7e6\nhi = 7.1e6\n",
        )
        .unwrap();
        std::fs::write(
            user.join("extra.toml"),
            "[[station]]\nfreq = 7_055_000\nname = \"club\"\n",
        )
        .unwrap();
        std::fs::write(user.join("broken.toml"), "[[band]]\nname = 3\n").unwrap();
        std::fs::write(user.join("notes.txt"), "not a plan").unwrap();

        let (plan, problems) = Plan::load(1, dir.path(), dir.path(), NOW);
        assert_eq!(plan.band_at(7_050_000.0).unwrap().name, "my 40");
        assert!(plan.bands().iter().all(|band| band.name != "20 m"));
        assert_eq!(
            plan.station_near(7_055_000.0, 1.0, NOW).unwrap().name,
            "club"
        );
        // The broadcast bands, untouched, are still there.
        assert_eq!(plan.band_at(6_000_000.0).unwrap().name, "49 m");
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].starts_with("broken.toml"));
    }

    #[test]
    fn bookmarks_are_part_of_the_plan() {
        let dir = tempfile::tempdir().unwrap();
        let (mut bookmarks, _) = Bookmarks::load(&dir.path().join(BOOKMARKS_FILE));
        bookmarks.add(Station {
            freq_hz: 6_070_000.0,
            name: "Channel 292".to_string(),
            mode: Some("am".to_string()),
            kind: Kind::Other,
            note: String::new(),
            schedule: None,
        });
        bookmarks.save().unwrap();
        let (plan, problems) = Plan::load(1, dir.path(), dir.path(), NOW);
        assert_eq!(problems, Vec::<String>::new());
        let station = plan.station_near(6_070_000.0, 1.0, NOW).unwrap();
        assert_eq!(station.kind, Kind::Bookmark);
    }

    #[test]
    fn only_what_is_on_the_air_is_shown_and_stepped_to() {
        let plan = Plan::from_files([file(
            r#"
            station = [
              { freq = 6_000_000, name = "Morning", schedule = { time = "0600-0800" } },
              { freq = 6_000_000, name = "Noon", schedule = { time = "1100-1300" } },
              { freq = 6_000_000, name = "Noon", schedule = { time = "1100-1400", days = "Mo" } },
              { freq = 6_010_000, name = "Weekend", schedule = { time = "0000-2400", days = "SaSu" } },
              { freq = 6_020_000, name = "Always" },
              { freq = 14_100_000, name = "NCDXF", kind = "beacon" },
            ]
            "#,
        )]);
        assert_eq!(NOW.date(), (2026, 12, 14));
        let names = |now: UtcTime| -> Vec<String> {
            plan.on_air(0.0, 30e6, now)
                .into_iter()
                .map(|station| station.name)
                .collect()
        };
        // The beacon whose turn it is at noon sharp is the first.
        assert_eq!(names(NOW), ["Noon", "Always", "NCDXF 4U1UN"]);
        assert_eq!(names(NOW.plus(10)), ["Noon", "Always", "NCDXF VE8AT"]);
        // Saturday morning.
        let saturday = NOW.plus(5 * 86_400 - 5 * 3600);
        assert_eq!(
            names(saturday),
            ["Morning", "Weekend", "Always", "NCDXF 4U1UN"]
        );
        assert_eq!(
            plan.next_station(6_000_000.0, true, NOW).unwrap().name,
            "Always"
        );
        assert_eq!(
            plan.next_station(6_020_000.0, false, NOW).unwrap().name,
            "Noon"
        );
        assert!(plan.station_near(6_010_000.0, 1.0, NOW).is_none());
        // All of it is still known.
        assert_eq!(plan.stations_in(0.0, 30e6).len(), 6);
    }

    #[test]
    fn fetched_schedules_are_part_of_the_plan() {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join(EIBI_DIR);
        std::fs::create_dir_all(&cache).unwrap();
        std::fs::write(
            cache.join(eibi::file_name(NOW)),
            b"kHz;Time;Days;ITU;Station;Lng;Target;Remarks;P;Start;Stop;
              6070;1100-1300;;D;Channel 292;E;Eu;;1;;
              6070;1300-1500;;D;R\xe1dio Later;E;Eu;;1;;
",
        )
        .unwrap();
        let (plan, problems) = Plan::load(1, Path::new("/nonexistent"), dir.path(), NOW);
        assert_eq!(problems, Vec::<String>::new());
        let on_air = plan.on_air(6_000_000.0, 6_100_000.0, NOW);
        assert_eq!(on_air.len(), 1);
        assert_eq!(on_air[0].name, "Channel 292");
        assert_eq!(on_air[0].mode.as_deref(), Some("am"));
        assert_eq!(plan.stations_in(6_070_000.0, 6_070_000.0).len(), 2);
        // Another season's file is not this season's.
        let (later, _) = Plan::load(
            1,
            Path::new("/nonexistent"),
            dir.path(),
            NOW.plus(200 * 86_400),
        );
        assert!(later.stations_in(6_070_000.0, 6_070_000.0).is_empty());
    }

    #[test]
    fn what_makes_no_sense_is_told_and_left_out() {
        let file = file(
            r#"
            region = 7
            [[band]]
            name = "backwards"
            lo = 2
            hi = 1
            [[band]]
            name = "fine"
            lo = 1
            hi = 10
            [[band.segment]]
            name = "outside"
            lo = 5
            hi = 20
            [[station]]
            freq = 0
            name = "nowhere"
            "#,
        );
        assert_eq!(file.problems().len(), 4);
        let plan = Plan::from_files([file]);
        assert_eq!(plan.bands().len(), 1);
        assert!(plan.bands()[0].segments.is_empty());
        assert!(plan.stations().is_empty());
    }
    #[test]
    fn a_later_file_has_the_word_where_two_name_a_frequency() {
        let station = |name: &str| {
            file(&format!(
                "[[station]]\nfreq = 9_500_000\nname = \"{name}\"\n"
            ))
        };
        let plan = Plan::from_files([station("Fetched"), station("Built in"), station("Mine")]);
        assert_eq!(
            plan.station_near(9_500_000.0, 100.0, NOW)
                .map(|s| s.name.as_str()),
            Some("Mine")
        );
        assert_eq!(plan.stations().len(), 3);
    }
}
