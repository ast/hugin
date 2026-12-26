use crate::channel_filter::ChannelFilter;
use crate::setting::{Setting, preset};
use crate::shape::Shape;
use hugin_plugin_api::{DemodInfo, Demodulator, PluginError};
use hugin_types::{FilterPreset, ParamDesc, ParamRole, ParamValue};
use num_complex::Complex32;

const RATE: u32 = 12_000;
/// Width of the filter's edges for a sharp, normal and soft shape, in Hz.
const TRANSITION_HZ: [f64; 3] = [100.0, 200.0, 400.0];
const LOW_CUT: Setting = Setting {
    id: "low_cut",
    label: "Low cut",
    min: 0.0,
    max: 1000.0,
    step: 50.0,
    default: 150.0,
    role: Some(ParamRole::PassbandInner),
};
const HIGH_CUT: Setting = Setting {
    id: "high_cut",
    label: "High cut",
    min: 1500.0,
    max: 4500.0,
    step: 50.0,
    default: 2850.0,
    role: Some(ParamRole::PassbandOuter),
};

/// Single sideband: the channel frequency is the suppressed carrier, and the
/// audio is the sideband above or below it moved down to 0 Hz.
#[derive(Debug, Clone)]
pub struct Ssb {
    upper: bool,
    low_cut: f64,
    high_cut: f64,
    filter: ChannelFilter,
}

impl Ssb {
    pub const USB: DemodInfo = DemodInfo {
        id: "hugin.demod.usb",
        name: "USB",
        channel_rate: RATE,
    };
    pub const LSB: DemodInfo = DemodInfo {
        id: "hugin.demod.lsb",
        name: "LSB",
        channel_rate: RATE,
    };

    pub fn upper() -> Ssb {
        Ssb::new(true)
    }

    pub fn lower() -> Ssb {
        Ssb::new(false)
    }

    fn new(upper: bool) -> Ssb {
        let edges = edges(upper, LOW_CUT.default, HIGH_CUT.default);
        Ssb {
            upper,
            low_cut: LOW_CUT.default,
            high_cut: HIGH_CUT.default,
            filter: ChannelFilter::new(RATE, TRANSITION_HZ, edges),
        }
    }
}

/// The edges of the sideband between two audio frequencies: above the
/// carrier, or mirrored below it.
fn edges(upper: bool, low_cut: f64, high_cut: f64) -> (f64, f64) {
    if upper {
        (low_cut, high_cut)
    } else {
        (-high_cut, -low_cut)
    }
}

impl Demodulator for Ssb {
    fn audio_rate(&self) -> u32 {
        RATE
    }

    fn params(&self) -> Vec<(ParamDesc, ParamValue)> {
        vec![
            LOW_CUT.describe(self.low_cut),
            HIGH_CUT.describe(self.high_cut),
            self.filter.describe_shape(),
        ]
    }

    fn presets(&self) -> Vec<FilterPreset> {
        // Named by the width passed. The narrow ones give up the lows,
        // which carry little of what makes speech understood.
        [
            ("1.8 k", 300.0, 2100.0),
            ("2.4 k", 200.0, 2600.0),
            ("2.7 k", 150.0, 2850.0),
            ("3.0 k", 100.0, 3100.0),
            ("4.0 k", 50.0, 4050.0),
        ]
        .into_iter()
        .map(|(label, low, high)| preset(label, &[(&LOW_CUT, low), (&HIGH_CUT, high)]))
        .collect()
    }

    fn set_param(&mut self, id: &str, value: &ParamValue) -> Result<ParamValue, PluginError> {
        let set = if id == LOW_CUT.id {
            self.low_cut = LOW_CUT.accept(value)?;
            self.low_cut
        } else if id == HIGH_CUT.id {
            self.high_cut = HIGH_CUT.accept(value)?;
            self.high_cut
        } else if id == Shape::ID {
            return self.filter.set_shape(value);
        } else {
            return Err(PluginError::UnknownParam(id.into()));
        };
        self.filter
            .set_edges_hz(edges(self.upper, self.low_cut, self.high_cut));
        Ok(ParamValue::Float(set))
    }

    fn passband(&self) -> (f32, f32) {
        let (lo, hi) = self.filter.edges_hz();
        (lo as f32, hi as f32)
    }

    fn process(&mut self, iq: &[Complex32], audio: &mut Vec<f32>) {
        // With the other sideband filtered away, the real part is the audio.
        audio.extend(self.filter.process(iq).iter().map(|z| z.re));
    }

    fn level(&self) -> Option<f32> {
        self.filter.level()
    }

    fn reset(&mut self) {
        self.filter.reset();
    }

    fn clone_box(&self) -> Box<dyn Demodulator> {
        let mut copy = self.clone();
        copy.reset();
        Box::new(copy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hugin_testsig::{level_db, tones};

    fn demodulate(mut ssb: Ssb, iq_tones: &[(f64, f64)]) -> Vec<f32> {
        let iq = tones(iq_tones, RATE as f64, 12_000);
        let mut audio = Vec::new();
        ssb.process(&iq, &mut audio);
        assert_eq!(audio.len(), iq.len());
        audio[audio.len() - 4096..].to_vec()
    }

    #[test]
    fn upper_sideband_becomes_audio() {
        let audio = demodulate(Ssb::upper(), &[(700.0, 0.2), (1900.0, 0.1)]);
        assert!((level_db(&audio, RATE as f64, 700.0) - 20.0 * 0.2f64.log10()).abs() < 0.1);
        assert!((level_db(&audio, RATE as f64, 1900.0) - 20.0 * 0.1f64.log10()).abs() < 0.1);
    }

    #[test]
    fn the_level_is_that_of_what_the_filter_lets_through() {
        let mut ssb = Ssb::upper();
        assert_eq!(ssb.level(), None);
        // A tone in the passband and a stronger one in the other sideband.
        let iq = tones(&[(700.0, 0.2), (-1900.0, 0.5)], RATE as f64, 48_000);
        let mut audio = Vec::new();
        ssb.process(&iq, &mut audio);
        let dbfs = 10.0 * ssb.level().unwrap().log10();
        // The tone's own power, but for the filter filling at the start.
        assert!((dbfs - 20.0 * 0.2f32.log10()).abs() < 0.3, "{dbfs}");
        ssb.reset();
        assert_eq!(ssb.level(), None);
    }

    #[test]
    fn the_other_sideband_is_rejected() {
        let audio = demodulate(Ssb::upper(), &[(-700.0, 0.2), (-1900.0, 0.2)]);
        assert!(level_db(&audio, RATE as f64, 700.0) < -70.0);
        assert!(level_db(&audio, RATE as f64, 1900.0) < -70.0);

        let audio = demodulate(Ssb::lower(), &[(700.0, 0.2)]);
        assert!(level_db(&audio, RATE as f64, 700.0) < -70.0);
    }

    #[test]
    fn lower_sideband_becomes_audio() {
        let audio = demodulate(Ssb::lower(), &[(-700.0, 0.2), (-1900.0, 0.1)]);
        assert!((level_db(&audio, RATE as f64, 700.0) - 20.0 * 0.2f64.log10()).abs() < 0.1);
        assert!((level_db(&audio, RATE as f64, 1900.0) - 20.0 * 0.1f64.log10()).abs() < 0.1);
    }

    #[test]
    fn the_filter_a_channel_starts_with_is_a_preset() {
        let usb = Ssb::upper();
        let params = usb.params();
        let current = params.iter().map(|(desc, value)| (desc.id.as_str(), value));
        let presets = usb.presets();
        let active = presets
            .iter()
            .position(|preset| preset.matches(current.clone()));
        assert_eq!(
            active.map(|index| presets[index].label.as_str()),
            Some("2.7 k")
        );
    }

    #[test]
    fn presets_can_be_set() {
        let mut lsb = Ssb::lower();
        for preset in lsb.presets() {
            for (id, value) in &preset.values {
                // Every value is within its setting's range.
                assert_eq!(
                    lsb.set_param(id, value).as_ref(),
                    Ok(value),
                    "{}",
                    preset.label
                );
            }
        }
        assert_eq!(lsb.passband(), (-4050.0, -50.0));
    }

    #[test]
    fn cut_settings_move_the_passband() {
        let mut usb = Ssb::upper();
        let mut lsb = Ssb::lower();
        assert_eq!(usb.passband(), (150.0, 2850.0));
        assert_eq!(lsb.passband(), (-2850.0, -150.0));
        assert_eq!(usb.params().len(), 3);

        assert_eq!(
            usb.set_param("high_cut", &ParamValue::Float(2000.0)),
            Ok(ParamValue::Float(2000.0))
        );
        assert_eq!(
            usb.set_param("low_cut", &ParamValue::Float(300.0)),
            Ok(ParamValue::Float(300.0))
        );
        assert_eq!(usb.passband(), (300.0, 2000.0));
        lsb.set_param("high_cut", &ParamValue::Float(9999.0))
            .unwrap();
        assert_eq!(lsb.passband(), (-4500.0, -150.0));

        let audio = demodulate(usb, &[(1000.0, 0.2), (2500.0, 0.2)]);
        assert!(level_db(&audio, RATE as f64, 1000.0) > -14.5);
        assert!(level_db(&audio, RATE as f64, 2500.0) < -70.0);
    }
}
