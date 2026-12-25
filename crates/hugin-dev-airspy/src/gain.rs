use crate::GainMode;
use hugin_device::DeviceError;
use hugin_types::{ParamDesc, ParamFlags, ParamKind, ParamValue};

const MODE: &str = "gain_mode";
const GAIN: &str = "gain";
const LNA: &str = "lna";
const MIXER: &str = "mixer";
const VGA: &str = "vga";
const LNA_AGC: &str = "lna_agc";
const MIXER_AGC: &str = "mixer_agc";

const GAIN_MAX: u8 = 21;
const LNA_MAX: u8 = 14;
const MIXER_MAX: u8 = 15;
const VGA_MAX: u8 = 15;

/// The gain settings of an Airspy, and what has to be sent to the device
/// for them. Knows nothing of the device, so it is tested without one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gain {
    pub mode: GainMode,
    /// The one setting of the linearity and sensitivity modes.
    pub gain: u8,
    pub lna: u8,
    pub mixer: u8,
    pub vga: u8,
    pub lna_agc: bool,
    pub mixer_agc: bool,
}

/// One call to the device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GainCall {
    Linearity(u8),
    Sensitivity(u8),
    Lna(u8),
    Mixer(u8),
    Vga(u8),
    LnaAgc(bool),
    MixerAgc(bool),
}

impl Default for Gain {
    fn default() -> Gain {
        Gain {
            mode: GainMode::default(),
            gain: 10,
            lna: 7,
            mixer: 7,
            vga: 7,
            lna_agc: false,
            mixer_agc: false,
        }
    }
}

fn desc(id: &str, label: &str, kind: ParamKind, default: ParamValue) -> ParamDesc {
    ParamDesc {
        id: id.into(),
        label: label.into(),
        group: Some("gain".into()),
        kind,
        default,
        unit: None,
        flags: ParamFlags {
            live: true,
            ..ParamFlags::default()
        },
        role: None,
    }
}

fn steps(max: u8) -> ParamKind {
    ParamKind::Int {
        min: 0,
        max: i64::from(max),
        step: 1,
    }
}

impl Gain {
    pub fn params(&self) -> Vec<(ParamDesc, ParamValue)> {
        let default = Gain::default();
        let modes = GainMode::ALL
            .into_iter()
            .map(|mode| (mode.id().to_string(), mode.label().to_string()))
            .collect();
        let int = |id, label, max, default: u8, value: u8| {
            (
                desc(id, label, steps(max), ParamValue::Int(default.into())),
                ParamValue::Int(value.into()),
            )
        };
        let switch = |id, label, default, value| {
            (
                desc(id, label, ParamKind::Bool, ParamValue::Bool(default)),
                ParamValue::Bool(value),
            )
        };
        vec![
            (
                desc(
                    MODE,
                    "Gain mode",
                    ParamKind::Enum { options: modes },
                    ParamValue::Str(default.mode.id().into()),
                ),
                ParamValue::Str(self.mode.id().into()),
            ),
            int(
                GAIN,
                "Gain (linearity, sensitivity)",
                GAIN_MAX,
                default.gain,
                self.gain,
            ),
            int(LNA, "LNA gain (manual)", LNA_MAX, default.lna, self.lna),
            int(
                MIXER,
                "Mixer gain (manual)",
                MIXER_MAX,
                default.mixer,
                self.mixer,
            ),
            int(VGA, "VGA gain (manual)", VGA_MAX, default.vga, self.vga),
            switch(LNA_AGC, "LNA AGC (manual)", default.lna_agc, self.lna_agc),
            switch(
                MIXER_AGC,
                "Mixer AGC (manual)",
                default.mixer_agc,
                self.mixer_agc,
            ),
        ]
    }

    /// Takes a new value for one setting, brought within its range.
    /// Returns the value as it now stands.
    pub fn set(&mut self, id: &str, value: &ParamValue) -> Result<ParamValue, DeviceError> {
        let invalid = |reason: &str| DeviceError::InvalidValue {
            id: id.to_string(),
            reason: reason.into(),
        };
        let step = |max: u8| {
            value
                .as_float()
                .filter(|step| step.is_finite())
                .map(|step| step.round().clamp(0.0, f64::from(max)) as u8)
                .ok_or_else(|| invalid("expected a number"))
        };
        let switch = || value.as_bool().ok_or_else(|| invalid("expected on or off"));
        Ok(match id {
            MODE => {
                self.mode = value
                    .as_str()
                    .and_then(GainMode::from_id)
                    .ok_or_else(|| invalid("expected 'linearity', 'sensitivity' or 'manual'"))?;
                ParamValue::Str(self.mode.id().into())
            }
            GAIN => {
                self.gain = step(GAIN_MAX)?;
                ParamValue::Int(self.gain.into())
            }
            LNA => {
                self.lna = step(LNA_MAX)?;
                ParamValue::Int(self.lna.into())
            }
            MIXER => {
                self.mixer = step(MIXER_MAX)?;
                ParamValue::Int(self.mixer.into())
            }
            VGA => {
                self.vga = step(VGA_MAX)?;
                ParamValue::Int(self.vga.into())
            }
            LNA_AGC => {
                self.lna_agc = switch()?;
                ParamValue::Bool(self.lna_agc)
            }
            MIXER_AGC => {
                self.mixer_agc = switch()?;
                ParamValue::Bool(self.mixer_agc)
            }
            _ => return Err(DeviceError::UnknownParam(id.to_string())),
        })
    }

    /// Whether `id` is one of the gain settings.
    pub fn has(id: &str) -> bool {
        [MODE, GAIN, LNA, MIXER, VGA, LNA_AGC, MIXER_AGC].contains(&id)
    }

    /// What to send to the device, in order, for the settings as they
    /// stand. A preset is one call, which sets the stages and turns the
    /// AGCs off; by hand, a stage whose AGC is on is left to it.
    pub fn calls(&self) -> Vec<GainCall> {
        match self.mode {
            GainMode::Linearity => vec![GainCall::Linearity(self.gain)],
            GainMode::Sensitivity => vec![GainCall::Sensitivity(self.gain)],
            GainMode::Manual => {
                let mut calls = vec![
                    GainCall::LnaAgc(self.lna_agc),
                    GainCall::MixerAgc(self.mixer_agc),
                ];
                if !self.lna_agc {
                    calls.push(GainCall::Lna(self.lna));
                }
                if !self.mixer_agc {
                    calls.push(GainCall::Mixer(self.mixer));
                }
                calls.push(GainCall::Vga(self.vga));
                calls
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hugin_device::DeviceError;
    use hugin_types::ParamValue;

    #[test]
    fn a_preset_is_one_call() {
        assert_eq!(Gain::default().calls(), vec![GainCall::Linearity(10)]);
        let mut gain = Gain::default();
        gain.set("gain_mode", &ParamValue::Str("sensitivity".into()))
            .unwrap();
        gain.set("gain", &ParamValue::Int(15)).unwrap();
        assert_eq!(gain.calls(), vec![GainCall::Sensitivity(15)]);
    }

    #[test]
    fn manual_skips_what_an_agc_sets() {
        let mut gain = Gain::default();
        gain.set("gain_mode", &ParamValue::Str("manual".into()))
            .unwrap();
        gain.set("lna_agc", &ParamValue::Bool(true)).unwrap();
        assert_eq!(
            gain.calls(),
            vec![
                GainCall::LnaAgc(true),
                GainCall::MixerAgc(false),
                GainCall::Mixer(7),
                GainCall::Vga(7)
            ]
        );
    }

    #[test]
    fn values_are_clamped_and_reported() {
        let mut gain = Gain::default();
        assert_eq!(
            gain.set("gain", &ParamValue::Int(40)),
            Ok(ParamValue::Int(21))
        );
        assert_eq!(
            gain.set("lna", &ParamValue::Int(-3)),
            Ok(ParamValue::Int(0))
        );
        assert_eq!(
            gain.set("lna", &ParamValue::Float(15.2)),
            Ok(ParamValue::Int(14))
        );
        assert_eq!(
            gain.set("vga", &ParamValue::Float(8.6)),
            Ok(ParamValue::Int(9))
        );
        assert_eq!(
            gain.set("nope", &ParamValue::Int(1)),
            Err(DeviceError::UnknownParam("nope".into()))
        );
        for (id, bad) in [
            ("gain", ParamValue::Bool(true)),
            ("gain", ParamValue::Float(f64::NAN)),
            ("gain_mode", ParamValue::Str("loud".into())),
            ("lna_agc", ParamValue::Int(1)),
        ] {
            assert!(
                matches!(gain.set(id, &bad), Err(DeviceError::InvalidValue { .. })),
                "{id} {bad:?}"
            );
        }
    }

    #[test]
    fn every_setting_is_described_with_its_value() {
        let mut gain = Gain::default();
        gain.set("mixer", &ParamValue::Int(3)).unwrap();
        let params = gain.params();
        let ids: Vec<&str> = params.iter().map(|(desc, _)| desc.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "gain_mode",
                "gain",
                "lna",
                "mixer",
                "vga",
                "lna_agc",
                "mixer_agc"
            ]
        );
        assert_eq!(params[0].1, ParamValue::Str("linearity".into()));
        assert_eq!(params[3].1, ParamValue::Int(3));
        assert!(
            params
                .iter()
                .all(|(desc, _)| desc.flags.live && desc.group.as_deref() == Some("gain"))
        );
    }
}
