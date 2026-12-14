use crate::{Estimate, RatedBand, Rating, SpaceWeather, Sun};
use hugin_bandplan::{Kind, Plan, UtcTime};
use hugin_types::Location;

/// Bands outside these are not shortwave, and the estimate says nothing
/// of them.
const SHORTWAVE_HZ: (f64, f64) = (1.5e6, 30e6);

/// The conditions at a receiver, put together for showing: the sun, the
/// space weather, and what the two suggest of each band.
#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    /// The moment the report is for.
    pub now: UtcTime,
    pub place: Location,
    pub sun: Sun,
    /// When the sun next rises (`true`) or sets, if it does within a day.
    pub sun_change: Option<(UtcTime, bool)>,
    /// The space weather and when it was fetched, if it has been.
    pub weather: Option<(SpaceWeather, UtcTime)>,
    /// What the weather and the sun suggest; nothing without the weather.
    pub estimate: Option<Estimate>,
    /// The amateur and broadcast bands on shortwave, by frequency, each
    /// with how it is likely to carry.
    pub bands: Vec<RatedBand>,
}

fn clock(at: UtcTime) -> String {
    let minute = at.minute_of_day();
    format!("{:02}:{:02} UTC", minute / 60, minute % 60)
}

impl Report {
    /// The conditions at `place` at `now`, for the bands of `plan`.
    pub fn new(
        place: Location,
        weather: Option<(SpaceWeather, UtcTime)>,
        plan: &Plan,
        now: UtcTime,
    ) -> Report {
        let estimate = weather.map(|(weather, _)| Estimate::new(place, now, &weather));
        let bands = match estimate {
            Some(estimate) => plan
                .bands_in(SHORTWAVE_HZ.0, SHORTWAVE_HZ.1)
                .filter(|band| matches!(band.kind, Kind::Amateur | Kind::Broadcast))
                .filter(|band| band.lo_hz >= SHORTWAVE_HZ.0)
                .map(|band| RatedBand {
                    name: band.name.clone(),
                    kind: band.kind,
                    lo_hz: band.lo_hz,
                    hi_hz: band.hi_hz,
                    rating: estimate.rate_band(band.lo_hz, band.hi_hz),
                })
                .collect(),
            None => Vec::new(),
        };
        Report {
            now,
            place,
            sun: Sun::at(place, now),
            sun_change: Sun::next_change(place, now),
            weather,
            estimate,
            bands,
        }
    }

    /// "day, 6° above the horizon, sets 14:24 UTC".
    pub fn sun_line(&self) -> String {
        let change = match self.sun_change {
            Some((at, true)) => format!("rises {}", clock(at)),
            Some((at, false)) => format!("sets {}", clock(at)),
            None => "neither rises nor sets today".to_string(),
        };
        format!(
            "{}, {:.0}° {} the horizon, {change}",
            self.sun.daylight().name(),
            self.sun.elevation_deg.abs(),
            if self.sun.elevation_deg < 0.0 {
                "below"
            } else {
                "above"
            },
        )
    }

    /// "solar flux 105, Kp 2.3, no storms (fetched 09:21 UTC)", if the
    /// space weather has been fetched; with how long ago, once that is
    /// more than an hour.
    pub fn weather_line(&self) -> Option<String> {
        let (weather, fetched) = self.weather?;
        let hours = (self.now.0 - fetched.0) / 3600;
        let age = match hours {
            ..1 => String::new(),
            1..24 => format!(", {hours} h ago"),
            _ => format!(", {} days ago", (hours + 12) / 24),
        };
        Some(format!(
            "{} (fetched {}{age})",
            weather.summary(),
            clock(fetched)
        ))
    }

    /// "long distances carry from about 3 to 17 MHz".
    pub fn estimate_line(&self) -> Option<String> {
        let estimate = self.estimate?;
        Some(format!(
            "long distances carry from about {:.0} to {:.0} MHz",
            estimate.luf_hz / 1e6,
            estimate.muf_hz / 1e6
        ))
    }

    /// The names of the bands of a kind that are rated so, in a line.
    pub fn bands_rated(&self, kind: Kind, rating: Rating) -> String {
        self.bands
            .iter()
            .filter(|band| band.kind == kind && band.rating == rating)
            .map(|band| band.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hugin_bandplan::PlanFile;

    #[test]
    fn a_report_says_what_there_is_to_say() {
        let plan = Plan::from_files([PlanFile::parse(
            r#"
            band = [
              { name = "MW", lo = 526_500, hi = 1_606_500, kind = "broadcast" },
              { name = "80 m", lo = 3_500_000, hi = 3_800_000, kind = "amateur" },
              { name = "Aero", lo = 5_480_000, hi = 5_680_000, kind = "aero" },
              { name = "20 m", lo = 14_000_000, hi = 14_350_000, kind = "amateur" },
              { name = "10 m", lo = 28_000_000, hi = 29_700_000, kind = "amateur" },
              { name = "2 m", lo = 144_000_000, hi = 146_000_000, kind = "amateur" },
            ]
            "#,
        )
        .unwrap()]);
        let place = Location::new(57.71, 11.97).unwrap();
        // Mid-morning in December.
        let now = UtcTime::from_date(2026, 12, 14, 9, 21);
        let weather = SpaceWeather {
            solar_flux: 105.0,
            kp: 2.33,
            radio_blackout: 0,
            radiation_storm: 0,
            geomagnetic_storm: 0,
        };

        let bare = Report::new(place, None, &plan, now);
        assert_eq!(bare.sun_line(), "day, 6° above the horizon, sets 14:25 UTC");
        assert_eq!(bare.weather_line(), None);
        assert_eq!(bare.estimate_line(), None);
        assert!(bare.bands.is_empty());

        let full = Report::new(place, Some((weather, now.plus(-600))), &plan, now);
        assert_eq!(
            full.weather_line().unwrap(),
            "solar flux 105, Kp 2.3, no storms (fetched 09:11 UTC)"
        );
        assert!(
            full.estimate_line()
                .unwrap()
                .starts_with("long distances carry from about")
        );
        // Weather that has not been refreshed says how old it is.
        let stale = |seconds: i64| {
            Report::new(place, Some((weather, now.plus(-seconds))), &plan, now)
                .weather_line()
                .unwrap()
        };
        assert!(stale(5 * 3600).ends_with("(fetched 04:21 UTC, 5 h ago)"));
        assert!(stale(40 * 3600).ends_with("(fetched 17:21 UTC, 2 days ago)"));
        // Shortwave amateur and broadcast bands only.
        let names: Vec<&str> = full.bands.iter().map(|band| band.name.as_str()).collect();
        assert_eq!(names, ["80 m", "20 m", "10 m"]);
        assert_eq!((full.bands[1].lo_hz, full.bands[1].hi_hz), (14e6, 14.35e6));
        assert_eq!(full.bands_rated(Kind::Amateur, Rating::Good), "80 m, 20 m");
        assert_eq!(full.bands_rated(Kind::Amateur, Rating::Closed), "10 m");
        assert_eq!(full.bands_rated(Kind::Broadcast, Rating::Good), "");
    }
}
