//! When the receiver is moved for a channel, and where to.
//!
//! The rule, in full:
//!
//! 1. A frequency within `REACH` of the receiver's centre (four tenths of
//!    the sample rate each way) is tuned without touching the receiver.
//! 2. For one further off, the receiver is moved so that the frequency
//!    comes to lie `PLACE` (a quarter of the sample rate) from the new
//!    centre: clear of the centre itself, where receivers have their DC
//!    spike and other artefacts, and clear of the edges, where their
//!    filters fall off.
//! 3. It lies on the side it was approached from: a frequency above the
//!    band ends up in the lower half of the new one, so that going on in
//!    the same direction there is most of a band before the receiver has
//!    to move again.
//! 4. The new centre is a whole number of kilohertz.

/// How far from the receiver's centre a channel may be tuned without the
/// receiver being moved, as a share of the sample rate.
pub const REACH: f64 = 0.40;

/// How far from the new centre a frequency lies after the receiver was
/// moved for it, as a share of the sample rate.
pub const PLACE: f64 = 0.25;

/// The receiver's centre is set to multiples of this, in Hz.
const ROUND_HZ: f64 = 1000.0;

/// Whether the receiver, at `center_hz` with `sample_rate`, takes a
/// frequency without being moved.
pub fn within_reach(freq_hz: f64, center_hz: f64, sample_rate: f64) -> bool {
    (freq_hz - center_hz).abs() <= REACH * sample_rate
}

/// The centre to move the receiver to for a frequency, or `None` if it
/// can stay where it is. `ranges` are the frequencies the receiver can be
/// set to, if known: the centre is kept inside them.
pub fn center_for(
    freq_hz: f64,
    center_hz: f64,
    sample_rate: f64,
    ranges: &[(f64, f64)],
) -> Option<f64> {
    if sample_rate <= 0.0 || within_reach(freq_hz, center_hz, sample_rate) {
        return None;
    }
    let side = if freq_hz > center_hz { 1.0 } else { -1.0 };
    let wanted = ((freq_hz + side * PLACE * sample_rate) / ROUND_HZ).round() * ROUND_HZ;
    // The nearest centre the receiver can be set to.
    let allowed = ranges
        .iter()
        .map(|&(lo, hi)| wanted.clamp(lo, hi.max(lo)))
        .min_by(|a, b| (a - wanted).abs().total_cmp(&(b - wanted).abs()))
        .unwrap_or(wanted);
    (allowed != center_hz).then_some(allowed)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f64 = 768_000.0;
    const CENTER: f64 = 7_100_000.0;

    fn moved(freq_hz: f64) -> Option<f64> {
        center_for(freq_hz, CENTER, RATE, &[])
    }

    #[test]
    fn what_is_within_reach_leaves_the_receiver_alone() {
        assert_eq!(moved(CENTER), None);
        assert_eq!(moved(CENTER + 300_000.0), None);
        assert_eq!(moved(CENTER - 0.40 * RATE), None);
        // The outermost tenth of the band is not within reach.
        assert!(moved(CENTER + 0.41 * RATE).is_some());
        assert!(moved(CENTER - 0.41 * RATE).is_some());
    }

    #[test]
    fn a_far_frequency_lands_a_quarter_from_the_centre() {
        // From below: in the lower half of the new band.
        let up = moved(14_074_000.0).unwrap();
        assert_eq!(up, 14_266_000.0);
        assert_eq!(up - 14_074_000.0, PLACE * RATE);
        // From above: in the upper half.
        let down = moved(3_573_000.0).unwrap();
        assert_eq!(down, 3_381_000.0);
        // Within reach of the new centre, clear of its middle and edges.
        for (freq_hz, center_hz) in [(14_074_000.0, up), (3_573_000.0, down)] {
            assert!(within_reach(freq_hz, center_hz, RATE));
            assert!((freq_hz - center_hz).abs() > 0.2 * RATE);
            assert_eq!(center_for(freq_hz, center_hz, RATE, &[]), None);
        }
        // A whole number of kilohertz, whatever was asked for.
        assert_eq!(moved(14_074_321.0).unwrap() % 1000.0, 0.0);
    }

    #[test]
    fn going_on_the_same_way_there_is_most_of_a_band_ahead() {
        // Step upwards out of the band: after the move there are 0.65 of
        // the sample rate to go before the next.
        let edge = CENTER + 0.40 * RATE + 100.0;
        let center = moved(edge).unwrap();
        let headroom = center + REACH * RATE - edge;
        assert!((headroom / RATE - 0.65).abs() < 0.01, "{headroom}");
    }

    #[test]
    fn the_receiver_is_not_asked_for_what_it_cannot_do() {
        let ranges = [(9_000.0, 31_000_000.0), (60_000_000.0, 260_000_000.0)];
        let at = |freq_hz: f64| center_for(freq_hz, CENTER, RATE, &ranges);
        // Long wave: a quarter below 153 kHz is below what it tunes to.
        assert_eq!(at(153_000.0), Some(9_000.0));
        // The top of shortwave: the upper limit of that range.
        assert_eq!(at(30_900_000.0), Some(31_000_000.0));
        // Between its ranges: the nearer one.
        assert_eq!(at(40_000_000.0), Some(31_000_000.0));
        assert_eq!(at(14_074_000.0), Some(14_266_000.0));
        assert_eq!(center_for(14e6, CENTER, 0.0, &ranges), None);
    }
}
