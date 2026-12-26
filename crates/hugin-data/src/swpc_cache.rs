use hugin_bandplan::UtcTime;
use hugin_prop::SpaceWeather;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// NOAA's Space Weather Prediction Center publishes these for anyone to
/// use; they are in the public domain.
const BASE_URL: &str = "https://services.swpc.noaa.gov";

/// The three files that are fetched: the name kept, and where it is.
const FILES: [(&str, &str); 3] = [
    ("kp.json", "/products/noaa-planetary-k-index.json"),
    ("flux.json", "/products/summary/10cm-flux.json"),
    ("scales.json", "/products/noaa-scales.json"),
];

/// How old the space weather may get before it is asked for again. Flares
/// show within minutes; the rest changes by the hour.
const FRESH_FOR: Duration = Duration::from_secs(30 * 60);

/// Older than this it says nothing of now.
const USELESS_AFTER: Duration = Duration::from_secs(2 * 86_400);

const MAX_BYTES: u64 = 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(30);

/// The space weather files, in the cache directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SwpcCache {
    dir: PathBuf,
    base_url: String,
}

impl SwpcCache {
    pub fn new(cache_dir: &Path) -> Self {
        SwpcCache {
            dir: cache_dir.join("swpc"),
            base_url: BASE_URL.to_string(),
        }
    }

    /// The same, fetched from somewhere else.
    pub fn from_url(mut self, base_url: &str) -> Self {
        self.base_url = base_url.to_string();
        self
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn url(&self) -> &str {
        &self.base_url
    }

    /// How long ago the files were fetched, if they are all there.
    fn age(&self) -> Option<Duration> {
        FILES
            .iter()
            .map(|(name, _)| {
                let modified = std::fs::metadata(self.dir.join(name))
                    .ok()?
                    .modified()
                    .ok()?;
                SystemTime::now().duration_since(modified).ok()
            })
            .max()
            .flatten()
            .filter(|_| FILES.iter().all(|(name, _)| self.dir.join(name).exists()))
    }

    /// Whether the space weather was fetched within the last half hour.
    pub fn is_fresh(&self) -> bool {
        self.age().is_some_and(|age| age < FRESH_FOR)
    }

    /// The space weather as last fetched and when that was, unless it is
    /// days old or not there.
    pub fn load(&self) -> Option<(SpaceWeather, UtcTime)> {
        let age = self.age().filter(|age| *age < USELESS_AFTER)?;
        let read = |index: usize| std::fs::read_to_string(self.dir.join(FILES[index].0)).ok();
        let weather = parse(&read(0)?, &read(1)?, &read(2)?).ok()?;
        let fetched = SystemTime::now()
            .checked_sub(age)?
            .duration_since(UNIX_EPOCH)
            .ok()?;
        Some((weather, UtcTime(fetched.as_secs() as i64)))
    }

    /// Fetches the space weather and keeps it.
    pub fn update(&self) -> Result<SpaceWeather, String> {
        let agent = crate::agent(TIMEOUT);
        let mut texts = Vec::new();
        for (_, path) in FILES {
            let url = format!("{}{path}", self.base_url);
            let text = agent
                .get(&url)
                .call()
                .and_then(|mut response| {
                    response
                        .body_mut()
                        .with_config()
                        .limit(MAX_BYTES)
                        .read_to_string()
                })
                .map_err(|err| format!("{url}: {err}"))?;
            texts.push(text);
        }
        // Nothing is kept unless all three make sense together.
        let weather = parse(&texts[0], &texts[1], &texts[2])
            .map_err(|reason| format!("{}: {reason}", self.base_url))?;
        let write = || -> std::io::Result<()> {
            std::fs::create_dir_all(&self.dir)?;
            for ((name, _), text) in FILES.iter().zip(&texts) {
                std::fs::write(self.dir.join(name), text)?;
            }
            Ok(())
        };
        write().map_err(|err| format!("{}: {err}", self.dir.display()))?;
        Ok(weather)
    }
}

/// The space weather in NOAA's three files: the planetary K index, the
/// 10.7 cm flux and the scales.
fn parse(kp: &str, flux: &str, scales: &str) -> Result<SpaceWeather, String> {
    let json = |text: &str, what: &str| {
        serde_json::from_str::<Value>(text).map_err(|err| format!("the {what} is not JSON: {err}"))
    };
    // The newest value is the last.
    let kp = json(kp, "K index")?
        .as_array()
        .and_then(|rows| rows.last())
        .and_then(|row| row["Kp"].as_f64())
        .filter(|kp| (0.0..=9.0).contains(kp))
        .ok_or("no K index in what came")?;
    let solar_flux = json(flux, "solar flux")?
        .as_array()
        .and_then(|rows| rows.first())
        .and_then(|row| row["flux"].as_f64())
        .filter(|flux| (40.0..=500.0).contains(flux))
        .ok_or("no solar flux in what came")?;
    // "0" is now; a scale is a digit in a string, or null for none.
    let scales = json(scales, "scales")?;
    let now = &scales["0"];
    if !now.is_object() {
        return Err("no scales in what came".to_string());
    }
    let scale = |letter: &str| {
        now[letter]["Scale"]
            .as_str()
            .and_then(|digit| digit.parse::<u8>().ok())
            .filter(|scale| *scale <= 5)
            .unwrap_or(0)
    };
    Ok(SpaceWeather {
        solar_flux,
        kp,
        radio_blackout: scale("R"),
        radiation_storm: scale("S"),
        geomagnetic_storm: scale("G"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_server::{ok, serve};

    const KP: &str = r#"[{"time_tag":"2026-12-14T03:00:00","Kp":2.67,"a_running":12,"station_count":8},
        {"time_tag":"2026-12-14T06:00:00","Kp":2.33,"a_running":9,"station_count":8}]"#;
    const FLUX: &str = r#"[{"flux":105,"time_tag":"2026-12-13T20:00:00"}]"#;
    const SCALES: &str = r#"{"0": {"DateStamp": "2026-12-14", "TimeStamp": "09:13:00",
        "R": {"Scale": "2", "Text": "moderate", "MinorProb": null, "MajorProb": null},
        "S": {"Scale": "0", "Text": "none", "Prob": null}, "G": {"Scale": null, "Text": null}},
        "1": {"R": {"Scale": null}, "S": {"Scale": null}, "G": {"Scale": "3"}}}"#;

    #[test]
    fn the_newest_values_are_read() {
        let weather = parse(KP, FLUX, SCALES).unwrap();
        assert_eq!(
            weather,
            SpaceWeather {
                solar_flux: 105.0,
                kp: 2.33,
                radio_blackout: 2,
                radiation_storm: 0,
                geomagnetic_storm: 0,
            }
        );
        assert!(parse("[]", FLUX, SCALES).is_err());
        assert!(parse(KP, r#"[{"flux":"high"}]"#, SCALES).is_err());
        assert!(parse(KP, FLUX, "[]").is_err());
        assert!(
            parse("<html>", FLUX, SCALES)
                .unwrap_err()
                .contains("K index")
        );
    }

    #[test]
    fn what_is_fetched_is_kept_for_later() {
        let dir = tempfile::tempdir().unwrap();
        let (base, server) = serve(vec![ok(KP), ok(FLUX), ok(SCALES)]);
        let cache = SwpcCache::new(dir.path()).from_url(&base);
        assert!(!cache.is_fresh());
        assert_eq!(cache.load(), None);

        let weather = cache.update().unwrap();
        assert_eq!(weather.solar_flux, 105.0);
        assert!(cache.is_fresh());
        let (kept, fetched) = cache.load().unwrap();
        assert_eq!(kept, weather);
        assert!((UtcTime::now().0 - fetched.0).abs() < 60);

        let asked = server.join().unwrap();
        assert!(asked[0].starts_with("GET /products/noaa-planetary-k-index.json "));
        assert!(asked[1].starts_with("GET /products/summary/10cm-flux.json "));
        assert!(asked[2].starts_with("GET /products/noaa-scales.json "));
    }

    #[test]
    fn nonsense_is_not_kept() {
        let dir = tempfile::tempdir().unwrap();
        let (base, server) = serve(vec![ok(KP), ok("[]"), ok(SCALES)]);
        let cache = SwpcCache::new(dir.path()).from_url(&base);
        assert!(cache.update().unwrap_err().contains("solar flux"));
        assert_eq!(cache.load(), None);
        assert!(!cache.dir().exists());
        server.join().unwrap();
    }
}
