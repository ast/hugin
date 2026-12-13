use crate::ParamValue;
use serde::{Deserialize, Serialize};

/// A named choice of filter settings a demodulator suggests, such as a
/// usual voice bandwidth. A client applies it by setting each parameter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FilterPreset {
    /// Short name for a menu or a button, e.g. `"2.4 k"`.
    pub label: String,
    /// Parameter ids with the values to set.
    pub values: Vec<(String, ParamValue)>,
}

impl FilterPreset {
    /// Whether the parameters in `current` have this preset's values.
    pub fn matches<'a>(
        &self,
        current: impl IntoIterator<Item = (&'a str, &'a ParamValue)>,
    ) -> bool {
        let current: Vec<(&str, &ParamValue)> = current.into_iter().collect();
        self.values.iter().all(|(id, wanted)| {
            current
                .iter()
                .find(|(have, _)| have == id)
                .is_some_and(|(_, value)| match (value.as_float(), wanted.as_float()) {
                    (Some(have), Some(wanted)) => (have - wanted).abs() < 1e-6,
                    _ => *value == wanted,
                })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_preset_matches_its_own_values() {
        let preset = FilterPreset {
            label: "2.4 k".into(),
            values: vec![
                ("low_cut".into(), ParamValue::Float(200.0)),
                ("high_cut".into(), ParamValue::Float(2600.0)),
            ],
        };
        let low = ParamValue::Float(200.0);
        let high = ParamValue::Int(2600);
        let shape = ParamValue::Str("sharp".into());
        // Other parameters do not matter, nor does int against float.
        assert!(preset.matches([("shape", &shape), ("high_cut", &high), ("low_cut", &low)]));
        let other = ParamValue::Float(2700.0);
        assert!(!preset.matches([("high_cut", &other), ("low_cut", &low)]));
        assert!(!preset.matches([("low_cut", &low)]));
    }
}
