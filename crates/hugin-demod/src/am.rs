use crate::setting::{Setting, preset};
use crate::shape::Shape;
use crate::{FILTER_ATTENUATION_DB, FILTER_FADE_S};
use hugin_dsp::design::kaiser::kaiser_bandpass;
use hugin_dsp::{ComplexFir, DcBlocker, Stage};
use hugin_plugin_api::{DemodInfo, Demodulator, PluginError};
use hugin_types::{FilterPreset, ParamDesc, ParamRole, ParamValue};
use num_complex::Complex32;

const RATE: u32 = 24_000;
/// Width of the filter's edges for a sharp, normal and soft shape, in Hz.
const TRANSITION_HZ: [f64; 3] = [300.0, 600.0, 1200.0];
const FADE: usize = (RATE as f64 * FILTER_FADE_S) as usize;
const BANDWIDTH: Setting = Setting {
    id: "bandwidth",
    label: "Bandwidth",
    min: 2000.0,
    max: 12_000.0,
    step: 100.0,
    default: 8000.0,
    role: Some(ParamRole::PassbandWidth),
};

/// Amplitude modulation by envelope detection.
#[derive(Debug, Clone)]
pub struct Am {
    bandwidth: f64,
    shape: Shape,
    filter: ComplexFir,
    dc: DcBlocker,
    filtered: Vec<Complex32>,
}

impl Am {
    pub const INFO: DemodInfo = DemodInfo {
        id: "hugin.demod.am",
        name: "AM",
        channel_rate: RATE,
    };

    pub fn new() -> Am {
        Am {
            bandwidth: BANDWIDTH.default,
            shape: Shape::default(),
            filter: ComplexFir::new(Self::taps(BANDWIDTH.default, Shape::default())),
            dc: DcBlocker::new(RATE as f32, 30.0),
            filtered: Vec::new(),
        }
    }

    /// The filter for these settings. Its length, and with it its delay,
    /// depends on the shape alone.
    fn taps(bandwidth: f64, shape: Shape) -> Vec<Complex32> {
        let half = bandwidth / 2.0;
        kaiser_bandpass(
            RATE as f64,
            -half,
            half,
            shape.pick(TRANSITION_HZ),
            FILTER_ATTENUATION_DB,
        )
    }
}

impl Default for Am {
    fn default() -> Self {
        Am::new()
    }
}

impl Demodulator for Am {
    fn audio_rate(&self) -> u32 {
        RATE
    }

    fn params(&self) -> Vec<(ParamDesc, ParamValue)> {
        vec![BANDWIDTH.describe(self.bandwidth), self.shape.describe()]
    }

    fn presets(&self) -> Vec<FilterPreset> {
        [
            ("5 k", 5000.0),
            ("6 k", 6000.0),
            ("8 k", 8000.0),
            ("10 k", 10_000.0),
        ]
        .into_iter()
        .map(|(label, width)| preset(label, &[(&BANDWIDTH, width)]))
        .collect()
    }

    fn set_param(&mut self, id: &str, value: &ParamValue) -> Result<ParamValue, PluginError> {
        let set = if id == BANDWIDTH.id {
            self.bandwidth = BANDWIDTH.accept(value)?;
            ParamValue::Float(self.bandwidth)
        } else if id == Shape::ID {
            self.shape = Shape::accept(value)?;
            self.shape.param_value()
        } else {
            return Err(PluginError::UnknownParam(id.into()));
        };
        self.filter
            .set_taps(Self::taps(self.bandwidth, self.shape), FADE);
        Ok(set)
    }

    fn passband(&self) -> (f32, f32) {
        let half = (self.bandwidth / 2.0) as f32;
        (-half, half)
    }

    fn process(&mut self, iq: &[Complex32], audio: &mut Vec<f32>) {
        self.filtered.clear();
        self.filter.process(iq, &mut self.filtered);
        let start = audio.len();
        audio.extend(self.filtered.iter().map(|z| z.norm()));
        // The carrier is a constant in the envelope; only the modulation is
        // audio.
        self.dc.process(&mut audio[start..]);
    }

    fn level(&self) -> Option<f32> {
        crate::mean_power(&self.filtered)
    }

    fn reset(&mut self) {
        self.filtered.clear();
        self.filter.reset();
        self.dc.reset();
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

    #[test]
    fn presets_fit_the_settings() {
        let mut demod = Am::new();
        let presets = demod.presets();
        let params = demod.params();
        let current = params.iter().map(|(desc, value)| (desc.id.as_str(), value));
        // The filter a channel starts with is one of them.
        let active = presets
            .iter()
            .position(|preset| preset.matches(current.clone()));
        assert_eq!(
            active.map(|index| presets[index].label.as_str()),
            Some("8 k")
        );
        // And every value is within its setting's range.
        for preset in &presets {
            for (id, value) in &preset.values {
                assert_eq!(demod.set_param(id, value).as_ref(), Ok(value));
            }
        }
    }

    #[test]
    fn recovers_the_modulating_tone() {
        // Carrier 0.1 with 80 % modulation by 1 kHz, tuned 200 Hz off: an
        // envelope detector does not care.
        let iq = tones(
            &[(200.0, 0.1), (1200.0, 0.04), (-800.0, 0.04)],
            RATE as f64,
            24_000,
        );
        let mut audio = Vec::new();
        Am::new().process(&iq, &mut audio);
        assert_eq!(audio.len(), iq.len());

        let settled = &audio[audio.len() - 8192..];
        // The envelope swings by depth times carrier: 0.08.
        assert!((level_db(settled, RATE as f64, 1000.0) - 20.0 * 0.08f64.log10()).abs() < 0.1);
        assert!(
            level_db(settled, RATE as f64, 0.0) < -70.0,
            "the carrier level was not removed"
        );
        assert!(level_db(settled, RATE as f64, 3000.0) < -70.0);
    }

    #[test]
    fn bandwidth_setting_limits_the_audio() {
        let mut am = Am::new();
        assert_eq!(am.passband(), (-4000.0, 4000.0));
        assert_eq!(
            am.set_param("bandwidth", &ParamValue::Float(4000.0)),
            Ok(ParamValue::Float(4000.0))
        );
        assert_eq!(am.passband(), (-2000.0, 2000.0));
        assert_eq!(am.params()[0].1, ParamValue::Float(4000.0));

        // 3 kHz modulation now falls outside the filter.
        let iq = tones(
            &[(0.0, 0.1), (3000.0, 0.04), (-3000.0, 0.04)],
            RATE as f64,
            24_000,
        );
        let mut audio = Vec::new();
        am.process(&iq, &mut audio);
        assert!(level_db(&audio[audio.len() - 8192..], RATE as f64, 3000.0) < -75.0);

        assert_eq!(
            am.set_param("bandwidth", &ParamValue::Int(50)),
            Ok(ParamValue::Float(2000.0))
        );
        assert!(matches!(
            am.set_param("pitch", &ParamValue::Int(1)),
            Err(PluginError::UnknownParam(_))
        ));
        assert!(matches!(
            am.set_param("bandwidth", &ParamValue::Str("wide".into())),
            Err(PluginError::InvalidValue { .. })
        ));
    }

    #[test]
    fn clone_box_keeps_settings() {
        let mut am = Am::new();
        am.set_param("bandwidth", &ParamValue::Float(5000.0))
            .unwrap();
        assert_eq!(am.clone_box().passband(), (-2500.0, 2500.0));
    }
}
