//! Peak decay for the spectrum trace: a signal that disappears fades out
//! instead of vanishing, which makes short transmissions easier to see.

use hugin_proto::SpectrumFrame;

/// Advances the displayed levels by one row.
///
/// `shown` and `new` are quantised levels (the units of
/// `SpectrumFrame::quantize`, `NO_DATA` among them), `shown` kept as floats
/// so that slow decays are not lost to rounding. Each column jumps up to a
/// stronger new level at once and otherwise falls by `drop` levels, never
/// below the new level.
pub fn decay_row(shown: &mut [f32], new: &[u8], drop: f32) {
    for (shown, &new) in shown.iter_mut().zip(new) {
        *shown = if new == SpectrumFrame::NO_DATA {
            0.0
        } else {
            (new as f32).max(*shown - drop)
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rises_at_once_and_falls_gradually() {
        let mut shown = vec![100.0, 100.0, 100.0];
        decay_row(&mut shown, &[150, 100, 40], 4.0);
        assert_eq!(shown, vec![150.0, 100.0, 96.0]);
        decay_row(&mut shown, &[40, 40, 40], 4.0);
        assert_eq!(shown, vec![146.0, 96.0, 92.0]);
    }

    #[test]
    fn never_falls_below_the_new_level() {
        let mut shown = vec![42.0];
        decay_row(&mut shown, &[40], 4.0);
        assert_eq!(shown, vec![40.0]);
    }

    #[test]
    fn slow_decay_accumulates_between_rows() {
        let mut shown = vec![100.0];
        for _ in 0..4 {
            decay_row(&mut shown, &[10], 0.25);
        }
        assert_eq!(shown, vec![99.0]);
    }

    #[test]
    fn no_decay_follows_the_signal() {
        let mut shown = vec![100.0];
        decay_row(&mut shown, &[10], f32::INFINITY);
        assert_eq!(shown, vec![10.0]);
    }

    #[test]
    fn columns_without_data_stay_empty() {
        let mut shown = vec![100.0, 0.0];
        decay_row(&mut shown, &[0, 50], 4.0);
        assert_eq!(shown, vec![0.0, 50.0]);
    }
}
