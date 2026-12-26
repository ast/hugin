use hugin_proto::SpectrumFrame;

/// The level at a frequency in a row of `levels` that covers `range`
/// in Hz, in dBFS; `None` where the row has nothing.
pub(super) fn level_at(levels: &[u8], (f_lo, f_hi): (f64, f64), freq_hz: f64) -> Option<f32> {
    if levels.is_empty() || !(f_lo..f_hi).contains(&freq_hz) {
        return None;
    }
    let bin = ((freq_hz - f_lo) / (f_hi - f_lo) * levels.len() as f64) as usize;
    SpectrumFrame::dequantize(*levels.get(bin)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_level_under_the_pointer() {
        // Four bins over 7.0 to 7.4 MHz; the second has no data.
        let levels = [1u8, 0, 81, 201];
        let range = (7.0e6, 7.4e6);
        assert_eq!(level_at(&levels, range, 7.05e6), Some(-180.0));
        assert_eq!(level_at(&levels, range, 7.15e6), None);
        assert_eq!(level_at(&levels, range, 7.25e6), Some(-120.0));
        assert_eq!(level_at(&levels, range, 7.39e6), Some(-30.0));
        // Outside the row, and with no row at all.
        assert_eq!(level_at(&levels, range, 7.4e6), None);
        assert_eq!(level_at(&levels, range, 6.9e6), None);
        assert_eq!(level_at(&[], range, 7.1e6), None);
    }
}
