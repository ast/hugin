//! Small pure functions for numbers shown to and entered by the user.

/// The smallest of 1, 2 or 5 times a power of ten that is at least `raw`.
pub fn nice_step(raw: f64) -> f64 {
    let magnitude = 10f64.powf(raw.max(1e-9).log10().floor());
    [1.0, 2.0, 5.0, 10.0]
        .into_iter()
        .map(|factor| factor * magnitude)
        .find(|&step| step >= raw)
        .unwrap_or(10.0 * magnitude)
}

/// A frequency in MHz with as many decimals as `resolution_hz` calls
/// for, without its unit: for a scale that says "MHz" once.
pub fn format_mhz(freq_hz: f64, resolution_hz: f64) -> String {
    let decimals = (6.0 - resolution_hz.max(1.0).log10().floor()).clamp(0.0, 6.0) as usize;
    format!("{:.*}", decimals, freq_hz / 1e6)
}

/// A frequency in MHz with as many decimals as `resolution_hz` calls for.
pub fn format_hz(freq_hz: f64, resolution_hz: f64) -> String {
    format!("{} MHz", format_mhz(freq_hz, resolution_hz))
}

/// A distance in frequency, as a filter's width or an edge's offset is
/// read: "2.7 kHz", "150 Hz", "-300 Hz".
pub fn format_width(hz: f64) -> String {
    if hz.abs() >= 1000.0 {
        let khz = format!("{:.2}", hz / 1000.0);
        format!("{} kHz", khz.trim_end_matches('0').trim_end_matches('.'))
    } else {
        format!("{hz:.0} Hz")
    }
}

/// The frequency `steps` steps from `freq_hz` on the grid of multiples of
/// `step_hz`. From between two grid points the first step goes to the next
/// grid point in that direction.
pub fn tune_step(freq_hz: f64, steps: i32, step_hz: f64) -> f64 {
    let position = freq_hz / step_hz;
    let on_grid = (position - position.round()).abs() < 1e-6;
    let start = if on_grid {
        position.round()
    } else if steps > 0 {
        position.floor()
    } else {
        position.ceil()
    };
    (start + steps as f64) * step_hz
}

/// Gain for a volume control position from 0 to 1. Squared, because
/// loudness is not heard linearly; unity gain sits at about 0.7.
pub fn volume_gain(position: f64) -> f32 {
    let position = position.clamp(0.0, 1.0);
    (2.0 * position * position) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nice_steps() {
        assert_eq!(nice_step(96_000.0), 100_000.0);
        assert_eq!(nice_step(12_000.0), 20_000.0);
        assert_eq!(nice_step(30.0), 50.0);
        assert_eq!(nice_step(100.0), 100.0);
    }

    #[test]
    fn frequency_labels() {
        assert_eq!(format_hz(7_100_000.0, 100_000.0), "7.1 MHz");
        assert_eq!(format_hz(7_123_456.0, 1000.0), "7.123 MHz");
        assert_eq!(format_hz(7_123_456.0, 1.0), "7.123456 MHz");
        assert_eq!(format_hz(14_000_000.0, 5e6), "14 MHz");
        assert_eq!(format_mhz(7_123_456.0, 1000.0), "7.123");
    }

    #[test]
    fn widths() {
        assert_eq!(format_width(2700.0), "2.7 kHz");
        assert_eq!(format_width(2850.0), "2.85 kHz");
        assert_eq!(format_width(6000.0), "6 kHz");
        assert_eq!(format_width(150.0), "150 Hz");
        assert_eq!(format_width(-300.0), "-300 Hz");
    }

    #[test]
    fn tuning_steps_land_on_the_grid() {
        assert_eq!(tune_step(7_200_000.0, 1, 10.0), 7_200_010.0);
        assert_eq!(tune_step(7_200_000.0, -3, 10.0), 7_199_970.0);
        assert_eq!(tune_step(7_200_000.0, 2, 1000.0), 7_202_000.0);
        // From off the grid, the first step only goes as far as the grid.
        assert_eq!(tune_step(7_200_437.0, 1, 1000.0), 7_201_000.0);
        assert_eq!(tune_step(7_200_437.0, -1, 1000.0), 7_200_000.0);
        assert_eq!(tune_step(7_200_437.0, -2, 1000.0), 7_199_000.0);
        assert_eq!(tune_step(7_200_433.0, 1, 10.0), 7_200_440.0);
    }

    #[test]
    fn volume_curve() {
        assert_eq!(volume_gain(0.0), 0.0);
        assert!((volume_gain(std::f64::consts::FRAC_1_SQRT_2) - 1.0).abs() < 1e-6);
        assert_eq!(volume_gain(1.0), 2.0);
        assert_eq!(volume_gain(7.0), 2.0);
    }
}
