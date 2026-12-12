use crate::FILTER_ATTENUATION_DB;
use crate::setting::Setting;
use hugin_dsp::design::kaiser::kaiser_bandpass;
use hugin_dsp::{ComplexFir, Mixer, Stage};
use hugin_plugin_api::{DemodInfo, Demodulator, PluginError};
use hugin_types::{ParamDesc, ParamValue};
use num_complex::Complex32;

const RATE: u32 = 12_000;
const BANDWIDTH: Setting = Setting {
    id: "bandwidth",
    label: "Bandwidth",
    min: 50.0,
    max: 2000.0,
    step: 50.0,
    default: 500.0,
};
const PITCH: Setting = Setting {
    id: "pitch",
    label: "Pitch",
    min: 300.0,
    max: 1200.0,
    step: 10.0,
    default: 700.0,
};

/// Morse code: the channel frequency is the signal's carrier, which is heard
/// as a tone at the chosen pitch while the key is down.
#[derive(Debug, Clone)]
pub struct Cw {
    bandwidth: f64,
    pitch: f64,
    filter: ComplexFir,
    /// Moves the filtered carrier from 0 Hz up to the pitch.
    bfo: Mixer,
    filtered: Vec<Complex32>,
    shifted: Vec<Complex32>,
}

impl Cw {
    pub const INFO: DemodInfo = DemodInfo {
        id: "hugin.demod.cw",
        name: "CW",
        channel_rate: RATE,
    };

    pub fn new() -> Cw {
        Cw {
            bandwidth: BANDWIDTH.default,
            pitch: PITCH.default,
            filter: Self::filter(BANDWIDTH.default),
            bfo: Mixer::new(PITCH.default, RATE as f64),
            filtered: Vec::new(),
            shifted: Vec::new(),
        }
    }

    fn filter(bandwidth: f64) -> ComplexFir {
        let half = bandwidth / 2.0;
        // Narrow filters get proportionally steep skirts.
        let transition = (bandwidth / 2.0).clamp(50.0, 300.0);
        ComplexFir::new(kaiser_bandpass(
            RATE as f64,
            -half,
            half,
            transition,
            FILTER_ATTENUATION_DB,
        ))
    }
}

impl Default for Cw {
    fn default() -> Self {
        Cw::new()
    }
}

impl Demodulator for Cw {
    fn audio_rate(&self) -> u32 {
        RATE
    }

    fn params(&self) -> Vec<(ParamDesc, ParamValue)> {
        vec![
            BANDWIDTH.describe(self.bandwidth),
            PITCH.describe(self.pitch),
        ]
    }

    fn set_param(&mut self, id: &str, value: &ParamValue) -> Result<ParamValue, PluginError> {
        if id == BANDWIDTH.id {
            self.bandwidth = BANDWIDTH.accept(value)?;
            self.filter = Self::filter(self.bandwidth);
            Ok(ParamValue::Float(self.bandwidth))
        } else if id == PITCH.id {
            self.pitch = PITCH.accept(value)?;
            self.bfo.set_shift(self.pitch, RATE as f64);
            Ok(ParamValue::Float(self.pitch))
        } else {
            Err(PluginError::UnknownParam(id.into()))
        }
    }

    fn passband(&self) -> (f32, f32) {
        let half = (self.bandwidth / 2.0) as f32;
        (-half, half)
    }

    fn process(&mut self, iq: &[Complex32], audio: &mut Vec<f32>) {
        self.filtered.clear();
        self.filter.process(iq, &mut self.filtered);
        self.shifted.clear();
        self.bfo.process(&self.filtered, &mut self.shifted);
        audio.extend(self.shifted.iter().map(|z| z.re));
    }

    fn reset(&mut self) {
        self.filter.reset();
        self.bfo.reset();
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

    fn demodulate(mut cw: Cw, iq_tones: &[(f64, f64)]) -> Vec<f32> {
        let iq = tones(iq_tones, RATE as f64, 12_000);
        let mut audio = Vec::new();
        cw.process(&iq, &mut audio);
        audio[audio.len() - 4096..].to_vec()
    }

    #[test]
    fn carrier_is_heard_at_the_pitch() {
        let audio = demodulate(Cw::new(), &[(0.0, 0.2)]);
        assert!((level_db(&audio, RATE as f64, 700.0) - 20.0 * 0.2f64.log10()).abs() < 0.1);

        // A signal 100 Hz high is heard 100 Hz higher.
        let audio = demodulate(Cw::new(), &[(100.0, 0.2)]);
        assert!((level_db(&audio, RATE as f64, 800.0) - 20.0 * 0.2f64.log10()).abs() < 0.1);
    }

    #[test]
    fn neighbours_are_filtered_out() {
        let audio = demodulate(Cw::new(), &[(600.0, 0.2), (-600.0, 0.2)]);
        assert!(level_db(&audio, RATE as f64, 1300.0) < -70.0);
        assert!(level_db(&audio, RATE as f64, 100.0) < -70.0);
    }

    #[test]
    fn settings() {
        let mut cw = Cw::new();
        assert_eq!(cw.passband(), (-250.0, 250.0));
        assert_eq!(
            cw.set_param("pitch", &ParamValue::Float(500.0)),
            Ok(ParamValue::Float(500.0))
        );
        assert_eq!(
            cw.set_param("bandwidth", &ParamValue::Float(100.0)),
            Ok(ParamValue::Float(100.0))
        );
        assert_eq!(cw.passband(), (-50.0, 50.0));
        assert_eq!(
            cw.set_param("pitch", &ParamValue::Float(5.0)),
            Ok(ParamValue::Float(300.0))
        );
        cw.set_param("pitch", &ParamValue::Float(500.0)).unwrap();

        let audio = demodulate(cw, &[(0.0, 0.2), (150.0, 0.2)]);
        assert!(level_db(&audio, RATE as f64, 500.0) > -14.5);
        assert!(level_db(&audio, RATE as f64, 650.0) < -70.0);
    }
}
