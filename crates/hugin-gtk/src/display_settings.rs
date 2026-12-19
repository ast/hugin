//! How the spectrum and the waterfall are scaled and laid out. These are
//! fixed until the user changes them: a level always sits at the same height
//! and has the same colour.

use crate::palette::Palette;
use hugin_proto::SpectrumFrame;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DisplaySettings {
    /// Level at the top of the spectrum plot, in dBFS.
    pub spectrum_ref_db: f32,
    /// Height of the spectrum plot, in dB.
    pub spectrum_range_db: f32,
    /// Level drawn in the weakest waterfall colour, in dBFS.
    pub waterfall_min_db: f32,
    /// Level drawn in the strongest waterfall colour, in dBFS.
    pub waterfall_max_db: f32,
    /// Share of the display height taken by the spectrum plot; the rest is
    /// waterfall.
    pub split: f64,
    /// How fast the trace falls after a signal disappears, in dB per
    /// second; zero shows every row as it is.
    pub decay_db_per_s: f32,
    /// The colours of the waterfall.
    pub palette: Palette,
    /// A second curve keeps the strongest level each frequency has had.
    pub peak_hold: bool,
}

impl Default for DisplaySettings {
    fn default() -> Self {
        DisplaySettings {
            spectrum_ref_db: -20.0,
            spectrum_range_db: 150.0,
            waterfall_min_db: -150.0,
            waterfall_max_db: -60.0,
            split: 0.3,
            decay_db_per_s: 30.0,
            palette: Palette::Classic,
            peak_hold: false,
        }
    }
}

impl DisplaySettings {
    pub const REF_DB: (f32, f32) = (-170.0, 20.0);
    pub const RANGE_DB: (f32, f32) = (10.0, 200.0);
    pub const WATERFALL_DB: (f32, f32) = (-190.0, 20.0);
    /// Least distance between the weakest and strongest waterfall level.
    pub const WATERFALL_GAP_DB: f32 = 5.0;
    pub const SPLIT: (f64, f64) = (0.1, 0.9);

    /// Levels at the bottom and top of the spectrum plot, in dBFS.
    pub fn spectrum_db(&self) -> (f32, f32) {
        (
            self.spectrum_ref_db - self.spectrum_range_db,
            self.spectrum_ref_db,
        )
    }

    /// Levels of the weakest and strongest waterfall colour, in dBFS.
    pub fn waterfall_db(&self) -> (f32, f32) {
        (self.waterfall_min_db, self.waterfall_max_db)
    }

    /// Trace decay in dB per second, if any.
    pub fn decay(&self) -> Option<f32> {
        (self.decay_db_per_s > 0.0).then_some(self.decay_db_per_s)
    }

    /// The same settings with every value brought within its limits.
    pub fn normalized(mut self) -> DisplaySettings {
        let or = |value: f32, fallback: f32| if value.is_finite() { value } else { fallback };
        let default = DisplaySettings::default();
        self.spectrum_ref_db =
            or(self.spectrum_ref_db, default.spectrum_ref_db).clamp(Self::REF_DB.0, Self::REF_DB.1);
        self.spectrum_range_db = or(self.spectrum_range_db, default.spectrum_range_db)
            .clamp(Self::RANGE_DB.0, Self::RANGE_DB.1);
        self.waterfall_min_db = or(self.waterfall_min_db, default.waterfall_min_db).clamp(
            Self::WATERFALL_DB.0,
            Self::WATERFALL_DB.1 - Self::WATERFALL_GAP_DB,
        );
        self.waterfall_max_db = or(self.waterfall_max_db, default.waterfall_max_db).clamp(
            self.waterfall_min_db + Self::WATERFALL_GAP_DB,
            Self::WATERFALL_DB.1,
        );
        self.split = if self.split.is_finite() {
            self.split.clamp(Self::SPLIT.0, Self::SPLIT.1)
        } else {
            default.split
        };
        self.decay_db_per_s = or(self.decay_db_per_s, default.decay_db_per_s).max(0.0);
        self
    }

    /// The spectrum scale moved by `db`, in whole decibels: positive shows
    /// stronger levels.
    pub fn shifted(mut self, db: f32) -> DisplaySettings {
        self.spectrum_ref_db = (self.spectrum_ref_db + db).round();
        self.normalized()
    }

    /// The spectrum range multiplied by `factor`, keeping the level that is
    /// `from_top` of the way down the plot (0 to 1) where it is.
    pub fn zoomed(mut self, factor: f32, from_top: f32) -> DisplaySettings {
        let anchor = self.spectrum_ref_db - from_top * self.spectrum_range_db;
        let range = (self.spectrum_range_db * factor)
            .round()
            .clamp(Self::RANGE_DB.0, Self::RANGE_DB.1);
        self.spectrum_range_db = range;
        self.spectrum_ref_db = (anchor + from_top * range).round();
        self.normalized()
    }

    /// Scales that suit a row of quantised levels: the spectrum from a
    /// little under the noise floor to a little over the strongest signal,
    /// the waterfall from just under the noise floor to 70 dB over it. All
    /// on multiples of 5 dB. `None` if the row holds no data.
    pub fn fitted_to(mut self, levels: &[u8]) -> Option<DisplaySettings> {
        let (floor, peak) = floor_and_peak(levels)?;
        let down = |db: f32| (db / 5.0).floor() * 5.0;
        let up = |db: f32| (db / 5.0).ceil() * 5.0;
        let bottom = down(floor - 10.0);
        let top = up(peak + 10.0).max(bottom + 60.0);
        self.spectrum_ref_db = top;
        self.spectrum_range_db = top - bottom;
        self.waterfall_min_db = down(floor - 5.0);
        self.waterfall_max_db = self.waterfall_min_db + 75.0;
        Some(self.normalized())
    }
}

/// The noise floor and the strongest level of a row of quantised levels, in
/// dBFS. `None` if the row holds no data.
fn floor_and_peak(levels: &[u8]) -> Option<(f32, f32)> {
    let mut histogram = [0usize; 256];
    for &level in levels {
        histogram[level as usize] += 1;
    }
    let total: usize = histogram[1..].iter().sum();
    if total == 0 {
        return None;
    }
    // The level a fifth of the bins lie below: noise, unless the band is
    // packed with signals.
    let mut below = 0;
    let floor = (1..=255u8).find(|&level| {
        below += histogram[level as usize];
        below * 5 >= total
    })?;
    let peak = (1..=255u8)
        .rev()
        .find(|&level| histogram[level as usize] > 0)?;
    Some((
        SpectrumFrame::dequantize(floor)?,
        SpectrumFrame::dequantize(peak)?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fitting_follows_floor_and_peak() {
        // Noise at -100 dBFS with one signal at -30 dBFS.
        let mut row = vec![SpectrumFrame::quantize(-100.0); 1000];
        row[500] = SpectrumFrame::quantize(-30.0);
        let fitted = DisplaySettings::default().fitted_to(&row).unwrap();
        assert_eq!(fitted.spectrum_db(), (-110.0, -20.0));
        assert_eq!(fitted.waterfall_db(), (-105.0, -30.0));

        // A quiet band still gets a usable span.
        let quiet = vec![SpectrumFrame::quantize(-100.0); 1000];
        let fitted = DisplaySettings::default().fitted_to(&quiet).unwrap();
        assert_eq!(fitted.spectrum_range_db, 60.0);

        // Bins outside the receiver's band are ignored.
        assert_eq!(DisplaySettings::default().fitted_to(&[0; 100]), None);
        let mut edge = vec![0u8; 500];
        edge.extend(quiet);
        let fitted = DisplaySettings::default().fitted_to(&edge).unwrap();
        assert_eq!(fitted.spectrum_db().0, -110.0);
    }

    #[test]
    fn fitting_leaves_layout_and_decay_alone() {
        let before = DisplaySettings {
            split: 0.5,
            decay_db_per_s: 10.0,
            ..DisplaySettings::default()
        };
        let row = vec![SpectrumFrame::quantize(-90.0); 100];
        let fitted = before.fitted_to(&row).unwrap();
        assert_eq!((fitted.split, fitted.decay_db_per_s), (0.5, 10.0));
    }

    #[test]
    fn shifting_moves_both_ends() {
        let shifted = DisplaySettings::default().shifted(7.4);
        assert_eq!(shifted.spectrum_db(), (-163.0, -13.0));
        // Never past the limits.
        let top = DisplaySettings::default().shifted(500.0);
        assert_eq!(top.spectrum_ref_db, DisplaySettings::REF_DB.1);
    }

    #[test]
    fn zooming_keeps_the_level_under_the_pointer() {
        let before = DisplaySettings {
            spectrum_ref_db: -20.0,
            spectrum_range_db: 100.0,
            ..DisplaySettings::default()
        };
        // Pointer 40 % down the plot: at -60 dBFS.
        let after = before.zoomed(0.5, 0.4);
        assert_eq!(after.spectrum_range_db, 50.0);
        assert_eq!(after.spectrum_ref_db - 0.4 * after.spectrum_range_db, -60.0);
        // The range has limits.
        assert_eq!(before.zoomed(0.01, 0.5).spectrum_range_db, 10.0);
        assert_eq!(before.zoomed(100.0, 0.5).spectrum_range_db, 200.0);
    }

    #[test]
    fn normalizing_repairs_bad_values() {
        let bad = DisplaySettings {
            spectrum_ref_db: f32::NAN,
            spectrum_range_db: 0.0,
            waterfall_min_db: -50.0,
            waterfall_max_db: -80.0,
            split: 3.0,
            decay_db_per_s: -1.0,
            ..DisplaySettings::default()
        }
        .normalized();
        assert_eq!(bad.spectrum_ref_db, -20.0);
        assert_eq!(bad.spectrum_range_db, 10.0);
        assert_eq!(bad.waterfall_db(), (-50.0, -45.0));
        assert_eq!(bad.split, 0.9);
        assert_eq!(bad.decay(), None);
    }
}
