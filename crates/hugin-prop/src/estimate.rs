use crate::sun::DARK_DEG;
use crate::{Rating, SpaceWeather, Sun};
use hugin_bandplan::UtcTime;
use hugin_types::Location;

/// How much higher than straight up the ionosphere returns a signal that
/// meets it at a slant, over a hop of some thousand kilometres.
const SLANT: f64 = 3.0;

/// A long hop from the middle latitudes mostly goes towards the equator,
/// and it is the ionosphere halfway along it that returns the signal:
/// this many degrees nearer the equator than the receiver.
const HALF_HOP_DEG: f64 = 12.0;

/// The share of the highest usable frequency that is reliably usable.
const RELIABLE: f64 = 0.85;

/// Below this share of the lowest usable frequency a band is closed;
/// between the two it is fair.
const ABSORBED: f64 = 0.8;

/// A rough guess at what the ionosphere over a place does to shortwave at
/// a moment.
///
/// This is rule-of-thumb arithmetic on the sun's height and the space
/// weather, not a propagation model: it knows nothing of the path, the
/// season's quirks or what the ionosphere is really doing today. It tells
/// "ten metres is worth a look" from "do not bother", and little more.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Estimate {
    /// The highest frequency likely returned over a long hop, in Hz.
    pub muf_hz: f64,
    /// The lowest frequency likely to get through the absorbing lower
    /// layers on the sunlit side, in Hz.
    pub luf_hz: f64,
}

impl Estimate {
    pub fn new(place: Location, now: UtcTime, weather: &SpaceWeather) -> Estimate {
        let sunspots = weather.sunspot_number();
        let towards_equator = place.lat_deg.abs().min(HALF_HOP_DEG) * place.lat_deg.signum();
        let halfway = Location {
            lat_deg: place.lat_deg - towards_equator,
            ..place
        };
        // The upper layer is lit as soon as the sun is over the horizon,
        // and from up there it rises early and sets late; how high the
        // sun stands matters less. It fills through the morning and
        // empties slowly after dusk, so its state follows the sun of some
        // hours ago as much as that of now.
        let lit_at = |hours_ago: i64| {
            let sun = Sun::at(halfway, now.plus(-hours_ago * 3600));
            // Lit little by little, from the end of twilight to 12° up.
            let risen = ((sun.elevation_deg - DARK_DEG) / 18.0).clamp(0.0, 1.0);
            risen * risen * (3.0 - 2.0 * risen) * (0.75 + 0.25 * sun.strength())
        };
        let lit = 0.5 * lit_at(0) + 0.3 * lit_at(2) + 0.2 * lit_at(4);
        // What comes straight back from the upper layer, in MHz: by night
        // and at midday, quiet sun to active.
        let night = 2.5 + 0.02 * sunspots;
        let midday = 5.0 + 0.045 * sunspots;
        let mut critical = night + (midday - night) * lit;
        // A disturbed magnetic field thins the layer, the more the nearer
        // the poles.
        let disturbed = (weather.kp - 4.0).max(0.0);
        let polar = (place.lat_deg.abs() / 60.0).clamp(0.3, 1.2);
        critical *= (1.0 - 0.12 * disturbed * polar).max(0.4);

        // The lower layers absorb by day, more with an active sun, and
        // much more while a flare lasts.
        let sunlit = Sun::at(place, now).strength();
        let flux = (weather.solar_flux / 100.0).clamp(0.6, 2.5);
        let flare = 5.0 * weather.radio_blackout as f64;
        let lowest = 1.5 + sunlit.sqrt() * (4.5 * flux + flare);

        Estimate {
            muf_hz: critical * SLANT * 1e6,
            luf_hz: lowest * 1e6,
        }
    }

    /// How a frequency is likely to carry over long distances.
    pub fn rate(&self, freq_hz: f64) -> Rating {
        if freq_hz > self.muf_hz || freq_hz < self.luf_hz * ABSORBED {
            Rating::Closed
        } else if freq_hz > self.muf_hz * RELIABLE || freq_hz < self.luf_hz {
            Rating::Fair
        } else {
            Rating::Good
        }
    }

    /// How a band is likely to carry: as its better end does.
    pub fn rate_band(&self, lo_hz: f64, hi_hz: f64) -> Rating {
        let middle = (lo_hz + hi_hz) / 2.0;
        self.rate(lo_hz)
            .max(self.rate(middle))
            .max(self.rate(hi_hz))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn weather(solar_flux: f64, kp: f64, radio_blackout: u8) -> SpaceWeather {
        SpaceWeather {
            solar_flux,
            kp,
            radio_blackout,
            radiation_storm: 0,
            geomagnetic_storm: 0,
        }
    }

    /// Somewhere at middle latitudes, at the equinox: noon is at 12 UTC.
    fn place() -> Location {
        Location::new(45.0, 0.0).unwrap()
    }

    fn at(hour: u8) -> UtcTime {
        UtcTime::from_date(2026, 3, 20, hour, 0)
    }

    #[test]
    fn the_high_bands_are_for_the_day_and_the_low_ones_for_the_night() {
        let quiet = weather(105.0, 2.0, 0);
        let noon = Estimate::new(place(), at(12), &quiet);
        let midnight = Estimate::new(place(), at(0), &quiet);
        assert!(noon.muf_hz > midnight.muf_hz * 1.5, "{noon:?} {midnight:?}");
        assert!(noon.luf_hz > midnight.luf_hz * 2.0, "{noon:?} {midnight:?}");
        // Twenty metres by day, eighty by night.
        assert_eq!(noon.rate(14_200_000.0), Rating::Good);
        assert_ne!(noon.rate(3_700_000.0), Rating::Good);
        assert_eq!(midnight.rate(3_700_000.0), Rating::Good);
        assert_eq!(midnight.rate(28_500_000.0), Rating::Closed);
        // The limits are where shortwave is, not somewhere absurd.
        for estimate in [noon, midnight] {
            assert!((5e6..45e6).contains(&estimate.muf_hz), "{estimate:?}");
            assert!((1e6..12e6).contains(&estimate.luf_hz), "{estimate:?}");
            assert!(estimate.luf_hz < estimate.muf_hz);
        }
    }

    #[test]
    fn an_active_sun_opens_ten_metres() {
        let low = Estimate::new(place(), at(12), &weather(70.0, 2.0, 0));
        let high = Estimate::new(place(), at(12), &weather(200.0, 2.0, 0));
        assert!(high.muf_hz > low.muf_hz * 1.4);
        assert_eq!(low.rate(28_500_000.0), Rating::Closed);
        assert_ne!(high.rate(28_500_000.0), Rating::Closed);
    }

    #[test]
    fn storms_and_flares_take_bands_away() {
        let calm = Estimate::new(place(), at(12), &weather(150.0, 2.0, 0));
        let storm = Estimate::new(place(), at(12), &weather(150.0, 7.0, 0));
        assert!(storm.muf_hz < calm.muf_hz * 0.85);
        let flare = Estimate::new(place(), at(12), &weather(150.0, 2.0, 3));
        assert!(flare.luf_hz > calm.luf_hz + 10e6);
        // A flare is nothing to the night side.
        let dark = Estimate::new(place(), at(0), &weather(150.0, 2.0, 3));
        let dark_calm = Estimate::new(place(), at(0), &weather(150.0, 2.0, 0));
        assert_eq!(dark.luf_hz, dark_calm.luf_hz);
    }

    #[test]
    fn a_band_is_rated_by_its_better_end() {
        let estimate = Estimate {
            muf_hz: 20e6,
            luf_hz: 5e6,
        };
        assert_eq!(estimate.rate(10e6), Rating::Good);
        assert_eq!(estimate.rate(18e6), Rating::Fair);
        assert_eq!(estimate.rate(21e6), Rating::Closed);
        assert_eq!(estimate.rate(4.5e6), Rating::Fair);
        assert_eq!(estimate.rate(3e6), Rating::Closed);
        assert_eq!(estimate.rate_band(19e6, 21e6), Rating::Fair);
        assert_eq!(estimate.rate_band(16e6, 22e6), Rating::Good);
        assert_eq!(estimate.rate_band(21e6, 21.45e6), Rating::Closed);
    }
}
