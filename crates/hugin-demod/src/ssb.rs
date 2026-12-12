use crate::FILTER_ATTENUATION_DB;
use crate::setting::Setting;
use hugin_dsp::design::kaiser::kaiser_bandpass;
use hugin_dsp::{ComplexFir, Stage};
use hugin_plugin_api::{DemodInfo, Demodulator, PluginError};
use hugin_types::{ParamDesc, ParamValue};
use num_complex::Complex32;

const RATE: u32 = 12_000;
const TRANSITION_HZ: f64 = 300.0;
const LOW_CUT: Setting = Setting {
    id: "low_cut",
    label: "Low cut",
    min: 0.0,
    max: 1000.0,
    step: 50.0,
    default: 150.0,
};
const HIGH_CUT: Setting = Setting {
    id: "high_cut",
    label: "High cut",
    min: 1500.0,
    max: 4500.0,
    step: 50.0,
    default: 2800.0,
};

/// Single sideband: the channel frequency is the suppressed carrier, and the
/// audio is the sideband above or below it moved down to 0 Hz.
#[derive(Debug, Clone)]
pub struct Ssb {
    upper: bool,
    low_cut: f64,
    high_cut: f64,
    filter: ComplexFir,
    filtered: Vec<Complex32>,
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
        let mut ssb = Ssb {
            upper,
            low_cut: LOW_CUT.default,
            high_cut: HIGH_CUT.default,
            filter: ComplexFir::new(vec![Complex32::new(1.0, 0.0)]),
            filtered: Vec::new(),
        };
        ssb.design();
        ssb
    }

    fn edges(&self) -> (f64, f64) {
        if self.upper {
            (self.low_cut, self.high_cut)
        } else {
            (-self.high_cut, -self.low_cut)
        }
    }

    fn design(&mut self) {
        let (lo, hi) = self.edges();
        self.filter = ComplexFir::new(kaiser_bandpass(
            RATE as f64,
            lo,
            hi,
            TRANSITION_HZ,
            FILTER_ATTENUATION_DB,
        ));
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
        ]
    }

    fn set_param(&mut self, id: &str, value: &ParamValue) -> Result<ParamValue, PluginError> {
        let set = if id == LOW_CUT.id {
            self.low_cut = LOW_CUT.accept(value)?;
            self.low_cut
        } else if id == HIGH_CUT.id {
            self.high_cut = HIGH_CUT.accept(value)?;
            self.high_cut
        } else {
            return Err(PluginError::UnknownParam(id.into()));
        };
        self.design();
        Ok(ParamValue::Float(set))
    }

    fn passband(&self) -> (f32, f32) {
        let (lo, hi) = self.edges();
        (lo as f32, hi as f32)
    }

    fn process(&mut self, iq: &[Complex32], audio: &mut Vec<f32>) {
        self.filtered.clear();
        self.filter.process(iq, &mut self.filtered);
        // With the other sideband filtered away, the real part is the audio.
        audio.extend(self.filtered.iter().map(|z| z.re));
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
    use crate::testutil::{level_db, tones};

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
    fn cut_settings_move_the_passband() {
        let mut usb = Ssb::upper();
        let mut lsb = Ssb::lower();
        assert_eq!(usb.passband(), (150.0, 2800.0));
        assert_eq!(lsb.passband(), (-2800.0, -150.0));
        assert_eq!(usb.params().len(), 2);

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
