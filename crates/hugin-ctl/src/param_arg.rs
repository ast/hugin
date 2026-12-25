use hugin_types::{ParamDesc, ParamKind, ParamValue};

/// Reads a value given on the command line as the parameter takes it.
pub fn parse_param_value(desc: &ParamDesc, text: &str) -> Result<ParamValue, String> {
    let refuse = |expected: &str| format!("{}: '{text}' is not {expected}", desc.id);
    match &desc.kind {
        ParamKind::Bool => match text {
            "on" | "true" | "yes" | "1" => Ok(ParamValue::Bool(true)),
            "off" | "false" | "no" | "0" => Ok(ParamValue::Bool(false)),
            _ => Err(refuse("on or off")),
        },
        ParamKind::Int { .. } => text
            .parse()
            .map(ParamValue::Int)
            .map_err(|_| refuse("a whole number")),
        ParamKind::Float { .. } => text
            .parse::<f64>()
            .ok()
            .filter(|value| value.is_finite())
            .map(ParamValue::Float)
            .ok_or_else(|| refuse("a number")),
        ParamKind::Enum { options } => {
            if options.iter().any(|(id, _)| id == text) {
                Ok(ParamValue::Str(text.to_string()))
            } else {
                let ids: Vec<&str> = options.iter().map(|(id, _)| id.as_str()).collect();
                Err(refuse(&format!("one of {}", ids.join(", "))))
            }
        }
        ParamKind::Text { .. } => Ok(ParamValue::Str(text.to_string())),
        ParamKind::Action => Ok(ParamValue::Bool(true)),
    }
}

/// A value as it is printed.
pub fn show_param_value(value: &ParamValue) -> String {
    match value {
        ParamValue::Bool(true) => "on".to_string(),
        ParamValue::Bool(false) => "off".to_string(),
        ParamValue::Int(value) => value.to_string(),
        ParamValue::Float(value) => value.to_string(),
        ParamValue::Str(value) => value.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hugin_types::{ParamFlags, ParamKind};

    fn desc(id: &str, kind: ParamKind) -> ParamDesc {
        ParamDesc {
            id: id.into(),
            label: id.into(),
            group: None,
            kind,
            default: ParamValue::Bool(false),
            unit: None,
            flags: ParamFlags::default(),
            role: None,
        }
    }

    fn int() -> ParamKind {
        ParamKind::Int {
            min: 0,
            max: 21,
            step: 1,
        }
    }

    #[test]
    fn a_value_is_read_as_its_parameter_takes_it() {
        let switch = desc("bias_tee", ParamKind::Bool);
        assert_eq!(parse_param_value(&switch, "on"), Ok(ParamValue::Bool(true)));
        assert_eq!(
            parse_param_value(&switch, "false"),
            Ok(ParamValue::Bool(false))
        );
        assert_eq!(
            parse_param_value(&desc("gain", int()), "12"),
            Ok(ParamValue::Int(12))
        );
        let float = ParamKind::Float {
            min: 0.0,
            max: 2e9,
            step: 1.0,
            log: false,
        };
        assert_eq!(
            parse_param_value(&desc("converter_lo", float), "124998700"),
            Ok(ParamValue::Float(124_998_700.0))
        );
        let modes = ParamKind::Enum {
            options: vec![
                ("linearity".into(), "Linearity".into()),
                ("manual".into(), "Manual".into()),
            ],
        };
        assert_eq!(
            parse_param_value(&desc("gain_mode", modes), "manual"),
            Ok(ParamValue::Str("manual".into()))
        );
    }

    #[test]
    fn a_value_of_the_wrong_kind_is_refused_by_name() {
        let err = parse_param_value(&desc("gain", int()), "abc").unwrap_err();
        assert!(err.contains("gain") && err.contains("abc"), "{err}");
        let err = parse_param_value(&desc("bias_tee", ParamKind::Bool), "maybe").unwrap_err();
        assert!(err.contains("bias_tee"), "{err}");
        let modes = ParamKind::Enum {
            options: vec![
                ("linearity".into(), "Linearity".into()),
                ("manual".into(), "Manual".into()),
            ],
        };
        let err = parse_param_value(&desc("gain_mode", modes), "loud").unwrap_err();
        assert!(err.contains("linearity") && err.contains("manual"), "{err}");
    }
}
