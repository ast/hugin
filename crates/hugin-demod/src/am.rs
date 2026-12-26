use crate::channel_filter::ChannelFilter;
use crate::setting::{Setting, preset};
use crate::shape::Shape;
use hugin_dsp::DcBlocker;
use hugin_plugin_api::{DemodInfo, Demodulator, PluginError};
use hugin_types::{FilterPreset, ParamDesc, ParamRole, ParamValue};
use num_complex::Complex32;

const RATE: u32 = 24_000;
/// Width of the filter's edges for a sharp, normal and soft shape, in Hz.
const TRANSITION_HZ: [f64; 3] = [300.0, 600.0, 1200.0];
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
    filter: ChannelFilter,
    dc: DcBlocker,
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
            filter: ChannelFilter::new(RATE, TRANSITION_HZ, around(BANDWIDTH.default)),
            dc: DcBlocker::new(RATE as f32, 30.0),
        }
    }
}

/// The edges of a passband this wide about the carrier.
fn around(bandwidth: f64) -> (f64, f64) {
    (-bandwidth / 2.0, bandwidth / 2.0)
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
        vec![
            BANDWIDTH.describe(self.bandwidth),
            self.filter.describe_shape(),
        ]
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
        if id == BANDWIDTH.id {
            self.bandwidth = BANDWIDTH.accept(value)?;
            self.filter.set_edges_hz(around(self.bandwidth));
            Ok(ParamValue::Float(self.bandwidth))
        } else if id == Shape::ID {
            self.filter.set_shape(value)
        } else {
            Err(PluginError::UnknownParam(id.into()))
        }
    }

    fn passband(&self) -> (f32, f32) {
        let (lo, hi) = self.filter.edges_hz();
        (lo as f32, hi as f32)
    }

    fn process(&mut self, iq: &[Complex32], audio: &mut Vec<f32>) {
        let start = audio.len();
        audio.extend(self.filter.process(iq).iter().map(|z| z.norm()));
        // The carrier is a constant in the envelope; only the modulation is
        // audio.
        self.dc.process(&mut audio[start..]);
    }

    fn level(&self) -> Option<f32> {
        self.filter.level()
    }

    fn reset(&mut self) {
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
    use hugin_testsig::{level_db, tones};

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
