use super::chip::Chip;
use super::level::Level;
use super::tile::Tile;
use hugin_bandplan::{Kind, UtcTime};
use hugin_prop::{Daylight, Report};

/// Everything the conditions section shows, worked out from a report.
#[derive(Debug, Clone, PartialEq)]
pub struct ConditionsModel {
    /// Said instead of everything else, when there is nothing to show.
    pub message: String,
    pub sun: Tile,
    pub storms: Tile,
    pub flux: Tile,
    pub kp: Tile,
    /// The frequencies that carry over long distances.
    pub carries: Tile,
    /// The same as numbers, in Hz, for drawing.
    pub range: Option<(f64, f64)>,
    /// The bands by frequency, lowest first.
    pub amateur: Vec<Chip>,
    pub broadcast: Vec<Chip>,
    /// The small print.
    pub note: String,
}

fn clock(at: UtcTime) -> String {
    let minute = at.minute_of_day();
    format!("{:02}:{:02}", minute / 60, minute % 60)
}

impl ConditionsModel {
    /// What to show for a report, or without one how to get one.
    /// `fetching` says why the space weather is missing or old, if there
    /// is something to say of that.
    pub fn new(report: Option<&Report>, fetching: &str) -> ConditionsModel {
        let Some(report) = report else {
            return ConditionsModel {
                message: "The engine has not been told where the receiver is. Start it with \
                          hugind --location 57.71,11.97, or say hugin-ctl location JO57xr."
                    .to_string(),
                sun: Tile::off(),
                storms: Tile::off(),
                flux: Tile::off(),
                kp: Tile::off(),
                carries: Tile::off(),
                range: None,
                amateur: Vec::new(),
                broadcast: Vec::new(),
                note: String::new(),
            };
        };

        let elevation = report.sun.elevation_deg;
        let height = format!(
            "{:.0}° {}",
            elevation.abs(),
            if elevation < 0.0 { "below" } else { "up" }
        );
        let sun = Tile::new(
            match report.sun.daylight() {
                Daylight::Day => "Day",
                Daylight::Twilight => "Twilight",
                Daylight::Night => "Night",
            },
            match report.sun_change {
                Some((at, true)) => format!("{height} · rises {} UTC", clock(at)),
                Some((at, false)) => format!("{height} · sets {} UTC", clock(at)),
                None => height,
            },
            Level::Normal,
        );

        let mut note = vec![report.place.to_string()];
        let (storms, flux, kp) = match report.weather {
            Some((weather, fetched)) => {
                let scales = [
                    ('R', weather.radio_blackout),
                    ('S', weather.radiation_storm),
                    ('G', weather.geomagnetic_storm),
                ];
                let worst = scales.iter().map(|(_, scale)| *scale).max().unwrap_or(0);
                let active: Vec<String> = scales
                    .iter()
                    .filter(|(_, scale)| *scale > 0)
                    .map(|(letter, scale)| format!("{letter}{scale}"))
                    .collect();
                let storms = Tile::new(
                    if active.is_empty() {
                        "Quiet".to_string()
                    } else {
                        active.join(" ")
                    },
                    "radio · radiation · magnetic",
                    match worst {
                        0 => Level::Normal,
                        1..=2 => Level::Caution,
                        _ => Level::Warning,
                    },
                );
                let flux = Tile::new(format!("{:.0}", weather.solar_flux), "", Level::Normal);
                let kp = Tile::new(
                    format!("{:.1}", weather.kp),
                    "",
                    if weather.kp >= 5.0 {
                        Level::Warning
                    } else if weather.kp >= 4.0 {
                        Level::Caution
                    } else {
                        Level::Normal
                    },
                );
                let hours = (report.now.0 - fetched.0) / 3600;
                note.push(match hours {
                    ..1 => format!("Space weather of {} UTC.", clock(fetched)),
                    1..24 => format!("Space weather {hours} h old."),
                    _ => format!("Space weather {} days old.", (hours + 12) / 24),
                });
                (storms, flux, kp)
            }
            None => {
                note.push(
                    "No space weather, so no estimate of the bands; everything else works \
                     as usual."
                        .to_string(),
                );
                (Tile::off(), Tile::off(), Tile::off())
            }
        };
        if !fetching.is_empty() {
            note.push(fetching.to_string());
        }

        let (carries, range) = match report.estimate {
            Some(estimate) => (
                Tile::new(
                    format!(
                        "{:.0} – {:.0} MHz",
                        estimate.luf_hz / 1e6,
                        estimate.muf_hz / 1e6
                    ),
                    "",
                    Level::Normal,
                ),
                Some((estimate.luf_hz, estimate.muf_hz)),
            ),
            None => (Tile::off(), None),
        };
        if report.estimate.is_some() {
            note.push("A rule of thumb, not a measurement.".to_string());
        }

        let chips = |kind: Kind| -> Vec<Chip> {
            report
                .bands
                .iter()
                .filter(|band| band.kind == kind)
                .map(|band| Chip {
                    label: band
                        .name
                        .strip_suffix(" m")
                        .unwrap_or(&band.name)
                        .to_string(),
                    about: format!("{}: {}. Click to go there.", band.name, band.rating.name()),
                    rating: band.rating,
                    lo_hz: band.lo_hz,
                    hi_hz: band.hi_hz,
                })
                .collect()
        };
        ConditionsModel {
            message: String::new(),
            sun,
            storms,
            flux,
            kp,
            carries,
            range,
            amateur: chips(Kind::Amateur),
            broadcast: chips(Kind::Broadcast),
            note: note.join(" "),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hugin_bandplan::{Plan, PlanFile};
    use hugin_prop::Rating;
    use hugin_prop::SpaceWeather;
    use hugin_types::Location;

    fn plan() -> Plan {
        Plan::from_files([PlanFile::parse(
            r#"
            band = [
              { name = "80 m", lo = 3_500_000, hi = 3_800_000, kind = "amateur" },
              { name = "49 m", lo = 5_900_000, hi = 6_200_000, kind = "broadcast" },
              { name = "10 m", lo = 28_000_000, hi = 29_700_000, kind = "amateur" },
            ]
            "#,
        )
        .unwrap()])
    }

    fn weather(kp: f64, radio_blackout: u8, geomagnetic_storm: u8) -> SpaceWeather {
        SpaceWeather {
            solar_flux: 105.0,
            kp,
            radio_blackout,
            radiation_storm: 0,
            geomagnetic_storm,
        }
    }

    /// Mid-morning in December, in Göteborg.
    fn report(weather: Option<SpaceWeather>, fetched_ago_s: i64) -> Report {
        let now = UtcTime::from_date(2026, 12, 14, 9, 21);
        Report::new(
            Location::new(57.71, 11.97).unwrap(),
            weather.map(|weather| (weather, now.plus(-fetched_ago_s))),
            &plan(),
            now,
        )
    }

    #[test]
    fn without_a_place_there_is_only_how_to_give_one() {
        let model = ConditionsModel::new(None, "");
        assert!(model.message.contains("hugind --location"));
        assert_eq!(model.sun.level, Level::Off);
        assert!(model.amateur.is_empty() && model.range.is_none());
    }

    #[test]
    fn a_quiet_day_shows_no_colour_but_the_bands() {
        let model = ConditionsModel::new(Some(&report(Some(weather(2.3, 0, 0)), 600)), "");
        assert_eq!(model.message, "");
        assert_eq!(model.sun.value, "Day");
        assert_eq!(model.sun.detail, "6° up · sets 14:25 UTC");
        assert_eq!(model.flux.value, "105");
        assert_eq!(
            (model.kp.value.as_str(), model.kp.level),
            ("2.3", Level::Normal)
        );
        assert_eq!(
            (model.storms.value.as_str(), model.storms.level),
            ("Quiet", Level::Normal)
        );
        assert!(model.carries.value.ends_with("MHz"));
        let (lo, hi) = model.range.unwrap();
        assert!(lo < hi && hi < 30e6);
        // Each band in its place, lowest first, read as its number.
        let labels: Vec<&str> = model.amateur.iter().map(|c| c.label.as_str()).collect();
        assert_eq!(labels, ["80", "10"]);
        assert_eq!(model.amateur[0].rating, Rating::Good);
        assert_eq!(model.amateur[1].rating, Rating::Closed);
        assert_eq!(model.amateur[1].about, "10 m: closed. Click to go there.");
        assert_eq!(
            (model.amateur[0].lo_hz, model.amateur[0].hi_hz),
            (3.5e6, 3.8e6)
        );
        assert_eq!(model.broadcast.len(), 1);
        assert!(
            model
                .note
                .starts_with("57.71° N, 11.97° E (JO57xr) Space weather of 09:11 UTC.")
        );
        assert!(model.note.ends_with("not a measurement."));
    }

    #[test]
    fn trouble_is_what_gets_the_colour() {
        let stirred = ConditionsModel::new(Some(&report(Some(weather(4.3, 1, 0)), 0)), "");
        assert_eq!(stirred.kp.level, Level::Caution);
        assert_eq!(
            (stirred.storms.value.as_str(), stirred.storms.level),
            ("R1", Level::Caution)
        );
        let storm = ConditionsModel::new(Some(&report(Some(weather(6.7, 1, 3)), 0)), "");
        assert_eq!(storm.kp.level, Level::Warning);
        assert_eq!(
            (storm.storms.value.as_str(), storm.storms.level),
            ("R1 G3", Level::Warning)
        );
    }

    #[test]
    fn what_is_missing_or_old_is_said_and_the_rest_shown() {
        let none = ConditionsModel::new(Some(&report(None, 0)), "It could not be fetched: offline");
        assert_eq!(none.sun.value, "Day");
        assert_eq!(none.flux.level, Level::Off);
        assert_eq!(none.carries.level, Level::Off);
        assert!(none.amateur.is_empty());
        assert!(none.note.contains("everything else works as usual"));
        assert!(none.note.ends_with("It could not be fetched: offline"));

        let old = ConditionsModel::new(Some(&report(Some(weather(2.0, 0, 0)), 5 * 3600)), "");
        assert!(old.note.contains("Space weather 5 h old."), "{}", old.note);
    }
}
