//! Stepping a setting the engine describes, without knowing what it is: by
//! its own step, within its own range.

use hugin_types::{ParamDesc, ParamKind, ParamValue};

/// The value `steps` steps from `current` for the setting `desc` describes,
/// held at the ends of its range. A choice moves through its options, a
/// switch goes on for a step up and off for a step down. `None` for
/// settings that have no steps, or if nothing would change.
pub fn stepped(desc: &ParamDesc, current: &ParamValue, steps: i32) -> Option<ParamValue> {
    let next = match &desc.kind {
        ParamKind::Float { min, max, step, .. } => {
            let step = if *step > 0.0 {
                *step
            } else {
                (max - min) / 100.0
            };
            let value = current.as_float()? + steps as f64 * step;
            // On the grid of steps, so that rounding does not pile up.
            let snapped = ((value - min) / step).round() * step + min;
            ParamValue::Float(snapped.clamp(*min, *max))
        }
        ParamKind::Int { min, max, step } => {
            let value = current.as_int()? + steps as i64 * (*step).max(1);
            ParamValue::Int(value.clamp(*min, *max))
        }
        ParamKind::Enum { options } => {
            let index = options
                .iter()
                .position(|(value, _)| Some(value.as_str()) == current.as_str())?;
            let last = options.len() as i64 - 1;
            let moved = (index as i64 + steps as i64).clamp(0, last) as usize;
            ParamValue::Str(options[moved].0.clone())
        }
        ParamKind::Bool => ParamValue::Bool(steps > 0),
        ParamKind::Text { .. } | ParamKind::Action => return None,
    };
    (next != *current && !desc.flags.read_only).then_some(next)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hugin_types::ParamFlags;

    fn desc(kind: ParamKind) -> ParamDesc {
        ParamDesc {
            id: "x".into(),
            label: "X".into(),
            group: None,
            kind,
            default: ParamValue::Bool(false),
            unit: None,
            flags: ParamFlags::default(),
            role: None,
        }
    }

    #[test]
    fn numbers_step_within_their_range() {
        let cut = desc(ParamKind::Float {
            min: 1500.0,
            max: 4500.0,
            step: 50.0,
            log: false,
        });
        let at = |value: f64| ParamValue::Float(value);
        assert_eq!(stepped(&cut, &at(2800.0), 1), Some(at(2850.0)));
        assert_eq!(stepped(&cut, &at(2800.0), -4), Some(at(2600.0)));
        // From off the grid, onto it.
        assert_eq!(stepped(&cut, &at(2810.0), 1), Some(at(2850.0)));
        // Held at the ends, where a further step changes nothing.
        assert_eq!(stepped(&cut, &at(4450.0), 5), Some(at(4500.0)));
        assert_eq!(stepped(&cut, &at(4500.0), 1), None);

        let gain = desc(ParamKind::Int {
            min: 0,
            max: 6,
            step: 1,
        });
        assert_eq!(
            stepped(&gain, &ParamValue::Int(5), 3),
            Some(ParamValue::Int(6))
        );
    }

    #[test]
    fn choices_and_switches_step_too() {
        let shape = desc(ParamKind::Enum {
            options: vec![
                ("sharp".into(), "Sharp".into()),
                ("normal".into(), "Normal".into()),
                ("soft".into(), "Soft".into()),
            ],
        });
        let at = |value: &str| ParamValue::Str(value.into());
        assert_eq!(stepped(&shape, &at("normal"), 1), Some(at("soft")));
        assert_eq!(stepped(&shape, &at("normal"), -1), Some(at("sharp")));
        assert_eq!(stepped(&shape, &at("soft"), 1), None);
        assert_eq!(stepped(&shape, &at("unheard of"), 1), None);

        let switch = desc(ParamKind::Bool);
        assert_eq!(
            stepped(&switch, &ParamValue::Bool(false), 1),
            Some(ParamValue::Bool(true))
        );
        assert_eq!(stepped(&switch, &ParamValue::Bool(false), -1), None);
    }

    #[test]
    fn what_cannot_be_stepped_is_left_alone() {
        let text = desc(ParamKind::Text { max_len: 8 });
        assert_eq!(stepped(&text, &ParamValue::Str("a".into()), 1), None);
        let mut fixed = desc(ParamKind::Int {
            min: 0,
            max: 9,
            step: 1,
        });
        fixed.flags.read_only = true;
        assert_eq!(stepped(&fixed, &ParamValue::Int(3), 1), None);
    }
}
