//! When the receiver is moved for a channel, and where to.
//!
//! The rule, in full:
//!
//! 1. A frequency within `REACH` of the receiver's centre (four tenths of
//!    the sample rate each way) is tuned without touching the receiver.
//! 2. For one further off, the receiver is centred on the frequency.

/// How far from the receiver's centre a channel may be tuned without the
/// receiver being moved, as a share of the sample rate. The outermost
/// tenth at each edge is left out: there the receiver's filters fall off.
pub const REACH: f64 = 0.40;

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
    // The nearest centre the receiver can be set to.
    let allowed = ranges
        .iter()
        .map(|&(lo, hi)| freq_hz.clamp(lo, hi.max(lo)))
        .min_by(|a, b| (a - freq_hz).abs().total_cmp(&(b - freq_hz).abs()))
        .unwrap_or(freq_hz);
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
    fn for_a_far_frequency_the_receiver_is_centred_on_it() {
        assert_eq!(moved(14_074_000.0), Some(14_074_000.0));
        assert_eq!(moved(3_573_000.0), Some(3_573_000.0));
        // To the hertz: where the receiver is, is where one tuned.
        assert_eq!(moved(14_074_321.0), Some(14_074_321.0));
        // And from there it stays, for all that is within reach.
        assert_eq!(center_for(14_100_000.0, 14_074_000.0, RATE, &[]), None);
    }

    #[test]
    fn the_receiver_is_not_asked_for_what_it_cannot_do() {
        let ranges = [(9_000.0, 31_000_000.0), (60_000_000.0, 260_000_000.0)];
        let at = |freq_hz: f64| center_for(freq_hz, CENTER, RATE, &ranges);
        assert_eq!(at(14_074_000.0), Some(14_074_000.0));
        // Below what it can be set to: the lowest it can.
        assert_eq!(at(5_000.0), Some(9_000.0));
        // Between its ranges: the nearer one.
        assert_eq!(at(40_000_000.0), Some(31_000_000.0));
        assert_eq!(at(55_000_000.0), Some(60_000_000.0));
        assert_eq!(center_for(14e6, CENTER, 0.0, &ranges), None);
    }
}
