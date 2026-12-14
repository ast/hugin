//! The NCDXF/IARU international beacon project: eighteen beacons around
//! the world that take turns on five frequencies, ten seconds each, every
//! three minutes. Which one is sending follows from the clock alone.

use crate::UtcTime;

/// The frequencies, in Hz. A beacon moves up one of them every ten
/// seconds.
const FREQS_HZ: [f64; 5] = [
    14_100_000.0,
    18_110_000.0,
    21_150_000.0,
    24_930_000.0,
    28_200_000.0,
];

/// The beacons in the order they send on 14.100 MHz from the full three
/// minutes: call sign and where it is.
const BEACONS: [(&str, &str); 18] = [
    ("4U1UN", "United Nations, New York"),
    ("VE8AT", "Inuvik, Canada"),
    ("W6WX", "Mount Umunhum, California"),
    ("KH6RS", "Maui, Hawaii"),
    ("ZL6B", "Masterton, New Zealand"),
    ("VK6RBP", "Rolystone, Australia"),
    ("JA2IGY", "Mount Asama, Japan"),
    ("RR9O", "Novosibirsk, Russia"),
    ("VR2B", "Hong Kong"),
    ("4S7B", "Colombo, Sri Lanka"),
    ("ZS6DN", "Pretoria, South Africa"),
    ("5Z4B", "Kariobangi, Kenya"),
    ("4X6TU", "Tel Aviv, Israel"),
    ("OH2B", "Lohja, Finland"),
    ("CS3B", "Madeira"),
    ("LU4AA", "Buenos Aires, Argentina"),
    ("OA4B", "Lima, Peru"),
    ("YV5B", "Caracas, Venezuela"),
];

/// Seconds a beacon sends on one frequency.
const SLOT_S: i64 = 10;

/// The beacon whose turn it is on a frequency: its call sign and where
/// it is. `None` if the frequency is not one of the five.
pub fn on_air(freq_hz: f64, now: UtcTime) -> Option<(&'static str, &'static str)> {
    let band = FREQS_HZ
        .iter()
        .position(|beacon_hz| (beacon_hz - freq_hz).abs() < 1.0)? as i64;
    let slot = now.0.div_euclid(SLOT_S);
    let index = (slot - band).rem_euclid(BEACONS.len() as i64);
    Some(BEACONS[index as usize])
}

/// Seconds until the next beacon takes over.
pub fn until_next(now: UtcTime) -> i64 {
    SLOT_S - now.0.rem_euclid(SLOT_S)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_beacons_take_turns_by_the_clock() {
        let hour = UtcTime::from_date(2026, 12, 14, 12, 0);
        let call = |freq_hz: f64, seconds: i64| on_air(freq_hz, hour.plus(seconds)).unwrap().0;
        assert_eq!(call(14_100_000.0, 0), "4U1UN");
        assert_eq!(call(14_100_000.0, 9), "4U1UN");
        assert_eq!(call(14_100_000.0, 10), "VE8AT");
        // The same beacon, ten seconds later, one band up.
        assert_eq!(call(18_110_000.0, 10), "4U1UN");
        assert_eq!(call(28_200_000.0, 40), "4U1UN");
        // Before its turn on the higher bands come the last of the round.
        assert_eq!(call(18_110_000.0, 0), "YV5B");
        // Round again after three minutes.
        assert_eq!(call(14_100_000.0, 180), "4U1UN");
        assert_eq!(call(14_100_000.0, 170), "YV5B");
        assert!(on_air(14_101_000.0, hour).is_none());
        assert_eq!(until_next(hour.plus(3)), 7);
        assert_eq!(until_next(hour), 10);
    }
}
