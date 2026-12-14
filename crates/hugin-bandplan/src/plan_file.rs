use crate::{Band, Station};
use serde::{Deserialize, Serialize};

/// One band plan file.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanFile {
    /// What the file holds, for people.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// The ITU region (1 to 3) the file is for; a file without one is
    /// for every region.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<u8>,
    #[serde(default, rename = "band", skip_serializing_if = "Vec::is_empty")]
    pub bands: Vec<Band>,
    #[serde(default, rename = "station", skip_serializing_if = "Vec::is_empty")]
    pub stations: Vec<Station>,
}

impl PlanFile {
    /// Reads a file's text. What does not parse is an error; what parses
    /// but makes no sense is told by `problems`.
    pub fn parse(text: &str) -> Result<Self, String> {
        toml::from_str(text).map_err(|err| err.to_string())
    }

    pub fn to_toml(&self) -> String {
        // A plan file has nothing a TOML document cannot hold.
        toml::to_string_pretty(self).unwrap_or_default()
    }

    /// What is wrong with the contents, one line each.
    pub fn problems(&self) -> Vec<String> {
        let mut problems = Vec::new();
        let sane = |hz: f64| hz.is_finite() && hz >= 0.0;
        if let Some(region) = self.region
            && !(1..=3).contains(&region)
        {
            problems.push(format!("region {region} is not 1, 2 or 3"));
        }
        for band in &self.bands {
            if !sane(band.lo_hz) || !sane(band.hi_hz) || band.lo_hz >= band.hi_hz {
                problems.push(format!(
                    "band \"{}\": lo must be below hi, both from zero up",
                    band.name
                ));
            }
            for segment in &band.segments {
                let inside = sane(segment.lo_hz)
                    && segment.lo_hz < segment.hi_hz
                    && band.lo_hz <= segment.lo_hz
                    && segment.hi_hz <= band.hi_hz;
                if !inside {
                    problems.push(format!(
                        "band \"{}\": segment \"{}\" is not inside the band",
                        band.name, segment.name
                    ));
                }
            }
        }
        for station in &self.stations {
            if !sane(station.freq_hz) || station.freq_hz == 0.0 {
                problems.push(format!(
                    "station \"{}\": freq must be above zero",
                    station.name
                ));
            }
        }
        problems
    }

    /// The file without what `problems` complains of.
    pub fn sound(mut self) -> Self {
        let sane = |hz: f64| hz.is_finite() && hz >= 0.0;
        self.bands
            .retain(|band| sane(band.lo_hz) && sane(band.hi_hz) && band.lo_hz < band.hi_hz);
        for band in &mut self.bands {
            let (lo, hi) = (band.lo_hz, band.hi_hz);
            band.segments.retain(|segment| {
                sane(segment.lo_hz)
                    && segment.lo_hz < segment.hi_hz
                    && lo <= segment.lo_hz
                    && segment.hi_hz <= hi
            });
        }
        self.stations
            .retain(|station| sane(station.freq_hz) && station.freq_hz > 0.0);
        self
    }
}
