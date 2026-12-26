use hugin_device::DeviceError;
use hugin_types::{ParamDesc, ParamFlags, ParamKind, ParamValue};

/// The attenuator has 6 dB steps.
const ATT_STEP_DB: i64 = 6;
const ATT_MAX_DB: i64 = 48;

const AGC: &str = "agc";
const AGC_THRESHOLD: &str = "agc_threshold";
const ATTENUATOR: &str = "attenuator";
const PREAMP: &str = "preamp";

/// The gain settings of the HF input, apart from the device: what they
/// are, and what a new value makes of them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct HfGain {
    pub agc: bool,
    pub agc_high_threshold: bool,
    pub attenuation_db: i64,
    pub preamp: bool,
}

impl Default for HfGain {
    fn default() -> Self {
        HfGain {
            agc: true,
            agc_high_threshold: false,
            attenuation_db: 0,
            preamp: false,
        }
    }
}

impl HfGain {
    /// The attenuator's setting as the library counts it.
    pub fn attenuator_steps(&self) -> u8 {
        (self.attenuation_db / ATT_STEP_DB) as u8
    }

    pub fn params(&self) -> Vec<(ParamDesc, ParamValue)> {
        let initial = HfGain::default();
        let thresholds = vec![
            ("low".to_string(), "Low".to_string()),
            ("high".to_string(), "High".to_string()),
        ];
        vec![
            (
                desc(AGC, "HF AGC", ParamKind::Bool, initial.value(AGC), None),
                self.value(AGC),
            ),
            (
                desc(
                    AGC_THRESHOLD,
                    "HF AGC threshold",
                    ParamKind::Enum {
                        options: thresholds,
                    },
                    initial.value(AGC_THRESHOLD),
                    None,
                ),
                self.value(AGC_THRESHOLD),
            ),
            (
                desc(
                    ATTENUATOR,
                    "HF attenuator (AGC off)",
                    ParamKind::Int {
                        min: 0,
                        max: ATT_MAX_DB,
                        step: ATT_STEP_DB,
                    },
                    initial.value(ATTENUATOR),
                    Some("dB"),
                ),
                self.value(ATTENUATOR),
            ),
            (
                desc(
                    PREAMP,
                    "HF preamplifier",
                    ParamKind::Bool,
                    initial.value(PREAMP),
                    None,
                ),
                self.value(PREAMP),
            ),
        ]
    }

    /// Takes a new value for a setting and returns it as it was taken.
    /// Nothing is changed by a value that is refused.
    pub fn set(&mut self, id: &str, value: &ParamValue) -> Result<ParamValue, DeviceError> {
        let invalid = |reason: &str| DeviceError::InvalidValue {
            id: id.to_string(),
            reason: reason.into(),
        };
        let on = || value.as_bool().ok_or_else(|| invalid("expected on or off"));
        match id {
            AGC => self.agc = on()?,
            AGC_THRESHOLD => {
                self.agc_high_threshold = match value.as_str() {
                    Some("low") => false,
                    Some("high") => true,
                    _ => return Err(invalid("expected 'low' or 'high'")),
                }
            }
            ATTENUATOR => {
                let db = value
                    .as_float()
                    .filter(|db| db.is_finite())
                    .ok_or_else(|| invalid("expected a number"))?;
                let steps = (db / ATT_STEP_DB as f64)
                    .round()
                    .clamp(0.0, (ATT_MAX_DB / ATT_STEP_DB) as f64);
                self.attenuation_db = steps as i64 * ATT_STEP_DB;
            }
            PREAMP => self.preamp = on()?,
            _ => return Err(DeviceError::UnknownParam(id.to_string())),
        }
        Ok(self.value(id))
    }

    fn value(&self, id: &str) -> ParamValue {
        match id {
            AGC => ParamValue::Bool(self.agc),
            AGC_THRESHOLD => ParamValue::Str(
                if self.agc_high_threshold {
                    "high"
                } else {
                    "low"
                }
                .into(),
            ),
            ATTENUATOR => ParamValue::Int(self.attenuation_db),
            _ => ParamValue::Bool(self.preamp),
        }
    }
}

fn desc(
    id: &str,
    label: &str,
    kind: ParamKind,
    default: ParamValue,
    unit: Option<&str>,
) -> ParamDesc {
    ParamDesc {
        id: id.into(),
        label: label.into(),
        group: Some("gain".into()),
        kind,
        default,
        unit: unit.map(str::to_string),
        flags: ParamFlags {
            live: true,
            ..ParamFlags::default()
        },
        role: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_attenuator_goes_to_its_nearest_step() {
        let mut gain = HfGain::default();
        assert_eq!(
            gain.set(ATTENUATOR, &ParamValue::Float(13.0)),
            Ok(ParamValue::Int(12))
        );
        assert_eq!(gain.attenuator_steps(), 2);
        assert_eq!(
            gain.set(ATTENUATOR, &ParamValue::Float(100.0)),
            Ok(ParamValue::Int(48))
        );
    }

    #[test]
    fn a_refused_value_changes_nothing() {
        let mut gain = HfGain::default();
        assert!(
            gain.set(AGC_THRESHOLD, &ParamValue::Str("mid".into()))
                .is_err()
        );
        assert!(gain.set(PREAMP, &ParamValue::Int(1)).is_err());
        assert!(gain.set("volume", &ParamValue::Bool(true)).is_err());
        assert_eq!(gain, HfGain::default());
        assert_eq!(gain.params().len(), 4);
    }
}
