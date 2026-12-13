use serde::{Deserialize, Serialize};

/// The value of a parameter described by a `ParamDesc`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ParamValue {
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
}

impl ParamValue {
    /// A value as a person types it: a number, `true` or `false`, or
    /// otherwise a word.
    pub fn from_text(text: &str) -> ParamValue {
        if let Ok(number) = text.parse::<f64>() {
            ParamValue::Float(number)
        } else if let Ok(on) = text.parse::<bool>() {
            ParamValue::Bool(on)
        } else {
            ParamValue::Str(text.to_string())
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            ParamValue::Bool(v) => Some(*v),
            _ => None,
        }
    }

    pub fn as_int(&self) -> Option<i64> {
        match self {
            ParamValue::Int(v) => Some(*v),
            _ => None,
        }
    }

    /// Integers are accepted where a float is expected.
    pub fn as_float(&self) -> Option<f64> {
        match self {
            ParamValue::Float(v) => Some(*v),
            ParamValue::Int(v) => Some(*v as f64),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            ParamValue::Str(v) => Some(v),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_as_typed() {
        assert_eq!(ParamValue::from_text("2400"), ParamValue::Float(2400.0));
        assert_eq!(ParamValue::from_text("-3.5"), ParamValue::Float(-3.5));
        assert_eq!(ParamValue::from_text("true"), ParamValue::Bool(true));
        assert_eq!(
            ParamValue::from_text("sharp"),
            ParamValue::Str("sharp".into())
        );
    }
}
