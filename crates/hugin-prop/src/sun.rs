use hugin_bandplan::UtcTime;
use hugin_types::Location;

/// The sun counts as risen when its middle is this far below the
/// horizon: its own half-width and the bending of light in the air.
const RISE_DEG: f64 = -0.833;

/// Below this the sky is dark: the end of civil twilight.
pub(crate) const DARK_DEG: f64 = -6.0;

/// How the sky is at a place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Daylight {
    Day,
    /// The sun is just below the horizon: the grey line, where the low
    /// bands open while the high ones have not yet closed.
    Twilight,
    Night,
}

impl Daylight {
    pub fn name(self) -> &'static str {
        match self {
            Daylight::Day => "day",
            Daylight::Twilight => "twilight",
            Daylight::Night => "night",
        }
    }
}

/// The sun as seen from a place at a moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sun {
    /// Degrees above the horizon; negative below it.
    pub elevation_deg: f64,
}

impl Sun {
    /// Where the sun is, by the Astronomical Almanac's low-precision
    /// formulas. Good to a few hundredths of a degree for the decades
    /// around now, which is far better than anything here needs.
    pub fn at(place: Location, now: UtcTime) -> Sun {
        // Days since noon on the first of January 2000.
        let days = now.0 as f64 / 86_400.0 - 10_957.5;
        let mean_longitude = 280.460 + 0.985_647_4 * days;
        let anomaly = (357.528 + 0.985_600_3 * days).to_radians();
        let ecliptic =
            (mean_longitude + 1.915 * anomaly.sin() + 0.020 * (2.0 * anomaly).sin()).to_radians();
        let tilt = (23.439 - 0.000_000_4 * days).to_radians();
        let right_ascension = (tilt.cos() * ecliptic.sin()).atan2(ecliptic.cos());
        let declination = (tilt.sin() * ecliptic.sin()).asin();
        // Where Greenwich points among the stars, in degrees.
        let sidereal = 15.0 * (18.697_374_558 + 24.065_709_824_419_08 * days);
        let hour_angle = (sidereal + place.lon_deg).to_radians() - right_ascension;
        let latitude = place.lat_deg.to_radians();
        let elevation = (latitude.sin() * declination.sin()
            + latitude.cos() * declination.cos() * hour_angle.cos())
        .asin();
        Sun {
            elevation_deg: elevation.to_degrees(),
        }
    }

    pub fn daylight(&self) -> Daylight {
        if self.elevation_deg >= RISE_DEG {
            Daylight::Day
        } else if self.elevation_deg >= DARK_DEG {
            Daylight::Twilight
        } else {
            Daylight::Night
        }
    }

    /// How much of its noon strength the sun's light has on the upper
    /// air overhead: the cosine of its angle from straight up, 0 at night.
    pub fn strength(&self) -> f64 {
        self.elevation_deg.to_radians().sin().max(0.0)
    }

    /// When the sun next rises or sets at a place, whichever comes first,
    /// within a day: the moment, and whether it is a rise. `None` where
    /// the sun stays up or down all day.
    pub fn next_change(place: Location, now: UtcTime) -> Option<(UtcTime, bool)> {
        let up = |at: UtcTime| Sun::at(place, at).elevation_deg >= RISE_DEG;
        let up_now = up(now);
        // To the minute, which is all a clock in the status line shows.
        (1..=24 * 60)
            .map(|minute| now.plus(minute * 60))
            .find(|at| up(*at) != up_now)
            .map(|at| (at, !up_now))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gothenburg() -> Location {
        Location::new(57.71, 11.97).unwrap()
    }

    #[test]
    fn the_sun_is_where_it_should_be() {
        // Noon at the equator on the March equinox: straight up, nearly.
        let equator = Location::new(0.0, 0.0).unwrap();
        let equinox = UtcTime::from_date(2026, 3, 20, 12, 7);
        assert!(Sun::at(equator, equinox).elevation_deg > 89.0);
        // Midnight there: straight down.
        assert!(Sun::at(equator, equinox.plus(12 * 3600)).elevation_deg < -89.0);

        // Göteborg in mid-December: at noon about nine degrees up.
        let noon = UtcTime::from_date(2026, 12, 14, 11, 7);
        let high = Sun::at(gothenburg(), noon).elevation_deg;
        assert!((high - 9.1).abs() < 0.3, "{high}");
        assert_eq!(Sun::at(gothenburg(), noon).daylight(), Daylight::Day);
        let night = Sun::at(gothenburg(), noon.plus(12 * 3600));
        assert_eq!(night.daylight(), Daylight::Night);
        assert_eq!(night.strength(), 0.0);
    }

    #[test]
    fn it_rises_and_sets_by_the_almanac() {
        // Göteborg, 14 December 2026: up at 08:47 and down at 15:21 local
        // time, which is an hour ahead of UTC.
        let midnight = UtcTime::from_date(2026, 12, 14, 0, 0);
        let (rise, is_rise) = Sun::next_change(gothenburg(), midnight).unwrap();
        assert!(is_rise);
        let minutes = |at: UtcTime| at.minute_of_day() as i32;
        assert!(
            (minutes(rise) - (7 * 60 + 47)).abs() <= 4,
            "{}",
            minutes(rise)
        );
        let (set, is_rise) = Sun::next_change(gothenburg(), rise.plus(60)).unwrap();
        assert!(!is_rise);
        assert!(
            (minutes(set) - (14 * 60 + 21)).abs() <= 4,
            "{}",
            minutes(set)
        );
        assert_eq!(
            Sun::at(gothenburg(), set.plus(600)).daylight(),
            Daylight::Twilight
        );

        // North of the polar circle in midwinter it does neither.
        let tromso = Location::new(69.65, 18.96).unwrap();
        assert_eq!(Sun::next_change(tromso, midnight), None);
    }
}
