use hugin_plugin_api::PluginError;
use hugin_types::{FilterPreset, ParamDesc, ParamFlags, ParamKind, ParamRole, ParamValue};

/// A numeric demodulator setting in hertz.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Setting {
    pub(crate) id: &'static str,
    pub(crate) label: &'static str,
    pub(crate) min: f64,
    pub(crate) max: f64,
    pub(crate) step: f64,
    pub(crate) default: f64,
    pub(crate) role: Option<ParamRole>,
}

impl Setting {
    pub(crate) fn describe(&self, value: f64) -> (ParamDesc, ParamValue) {
        let desc = ParamDesc {
            id: self.id.into(),
            label: self.label.into(),
            group: None,
            kind: ParamKind::Float {
                min: self.min,
                max: self.max,
                step: self.step,
                log: false,
            },
            default: ParamValue::Float(self.default),
            unit: Some("Hz".into()),
            flags: ParamFlags {
                live: true,
                ..ParamFlags::default()
            },
            role: self.role,
        };
        (desc, ParamValue::Float(value))
    }

    /// The nearest allowed value to the one asked for.
    pub(crate) fn accept(&self, value: &ParamValue) -> Result<f64, PluginError> {
        match value.as_float() {
            Some(v) if v.is_finite() => Ok(v.clamp(self.min, self.max)),
            _ => Err(PluginError::InvalidValue {
                id: self.id.into(),
                reason: "expected a number".into(),
            }),
        }
    }
}

/// A preset that sets one or two numeric settings.
pub(crate) fn preset(label: &str, values: &[(&Setting, f64)]) -> FilterPreset {
    FilterPreset {
        label: label.into(),
        values: values
            .iter()
            .map(|(setting, value)| (setting.id.to_string(), ParamValue::Float(*value)))
            .collect(),
    }
}
