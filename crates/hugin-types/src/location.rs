use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

/// A place on Earth: where a receiver's antenna is.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Location {
    /// Degrees north of the equator, -90 to 90.
    pub lat_deg: f64,
    /// Degrees east of Greenwich, -180 to 180.
    pub lon_deg: f64,
}

impl Location {
    /// The place, if the numbers are a place.
    pub fn new(lat_deg: f64, lon_deg: f64) -> Option<Location> {
        ((-90.0..=90.0).contains(&lat_deg) && (-180.0..=180.0).contains(&lon_deg))
            .then_some(Location { lat_deg, lon_deg })
    }

    /// The Maidenhead locator of the place, six characters: `JO57xq`.
    pub fn locator(&self) -> String {
        let lon = (self.lon_deg + 180.0).clamp(0.0, 359.999_999);
        let lat = (self.lat_deg + 90.0).clamp(0.0, 179.999_999);
        let letter = |base: u8, index: f64| (base + index as u8) as char;
        [
            letter(b'A', lon / 20.0),
            letter(b'A', lat / 10.0),
            letter(b'0', lon % 20.0 / 2.0),
            letter(b'0', lat % 10.0),
            letter(b'a', lon % 2.0 * 12.0),
            letter(b'a', lat % 1.0 * 24.0),
        ]
        .iter()
        .collect()
    }

    /// The middle of the square a Maidenhead locator of four or six
    /// characters names.
    fn from_locator(text: &str) -> Option<Location> {
        let chars: Vec<char> = text.chars().collect();
        if chars.len() != 4 && chars.len() != 6 {
            return None;
        }
        let within = |c: char, base: char, count: u32| {
            let index = (c.to_ascii_lowercase() as u32).checked_sub(base as u32)?;
            (index < count).then_some(index as f64)
        };
        let mut lon = within(chars[0], 'a', 18)? * 20.0 + within(chars[2], '0', 10)? * 2.0;
        let mut lat = within(chars[1], 'a', 18)? * 10.0 + within(chars[3], '0', 10)?;
        if chars.len() == 6 {
            lon += (within(chars[4], 'a', 24)? + 0.5) / 12.0;
            lat += (within(chars[5], 'a', 24)? + 0.5) / 24.0;
        } else {
            lon += 1.0;
            lat += 0.5;
        }
        Location::new(lat - 90.0, lon - 180.0)
    }
}

impl FromStr for Location {
    type Err = String;

    /// `57.71,11.97` (north, east; south and west negative) or a
    /// Maidenhead locator, `JO57` or `JO57xq`.
    fn from_str(text: &str) -> Result<Self, String> {
        let text = text.trim();
        let place = match text.split_once(',') {
            Some((lat, lon)) => match (lat.trim().parse(), lon.trim().parse()) {
                (Ok(lat), Ok(lon)) => Location::new(lat, lon),
                _ => None,
            },
            None => Location::from_locator(text),
        };
        place.ok_or_else(|| {
            format!("'{text}' is not a place: write LATITUDE,LONGITUDE in degrees (57.71,11.97) or a locator (JO57xq)")
        })
    }
}

impl fmt::Display for Location {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let north = if self.lat_deg < 0.0 { 'S' } else { 'N' };
        let east = if self.lon_deg < 0.0 { 'W' } else { 'E' };
        write!(
            f,
            "{:.2}° {north}, {:.2}° {east} ({})",
            self.lat_deg.abs(),
            self.lon_deg.abs(),
            self.locator()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_are_read_as_degrees_or_as_a_locator() {
        let gothenburg: Location = "57.71, 11.97".parse().unwrap();
        assert_eq!(gothenburg, Location::new(57.71, 11.97).unwrap());
        assert_eq!(gothenburg.locator(), "JO57xr");
        assert_eq!(gothenburg.to_string(), "57.71° N, 11.97° E (JO57xr)");

        let square: Location = "jo57XR".parse().unwrap();
        assert!((square.lat_deg - 57.71).abs() < 0.03, "{square:?}");
        assert!((square.lon_deg - 11.97).abs() < 0.05, "{square:?}");
        let field: Location = "JO57".parse().unwrap();
        assert_eq!((field.lat_deg, field.lon_deg), (57.5, 11.0));

        // South and west of the origin.
        let lima = Location::new(-12.05, -77.04).unwrap();
        assert_eq!(lima.locator(), "FH17lw");
        assert_eq!(lima.to_string(), "12.05° S, 77.04° W (FH17lw)");

        for nowhere in ["", "91,0", "0,181", "north", "JO5", "ZZ00", "57.71"] {
            assert!(nowhere.parse::<Location>().is_err(), "{nowhere}");
        }
    }
}
