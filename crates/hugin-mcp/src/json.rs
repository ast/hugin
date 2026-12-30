//! The engine's state as JSON a reader can take in at a glance, and values
//! from JSON as the engine wants them.

use hugin_proto::{ChannelState, DemodDesc, DeviceState, EngineState, SpectrumConfig};
use hugin_types::{ParamDesc, ParamKind, ParamValue};
use serde_json::{Value, json};

/// A number rounded to `decimals` places, so that results are not padded
/// with digits that mean nothing.
pub fn rounded(value: f64, decimals: i32) -> Value {
    if !value.is_finite() {
        return Value::Null;
    }
    let scale = 10f64.powi(decimals);
    json!((value * scale).round() / scale)
}

pub fn param_value(value: &ParamValue) -> Value {
    match value {
        ParamValue::Bool(on) => json!(on),
        ParamValue::Int(number) => json!(number),
        ParamValue::Float(number) => json!(number),
        ParamValue::Str(text) => json!(text),
    }
}

/// A setting's value from JSON: a number, true or false, or a string.
pub fn to_param_value(value: &Value) -> Result<ParamValue, String> {
    match value {
        Value::Bool(on) => Ok(ParamValue::Bool(*on)),
        Value::Number(number) => number
            .as_f64()
            .map(ParamValue::Float)
            .ok_or_else(|| format!("{number} is not a number the engine can take")),
        Value::String(text) => Ok(ParamValue::Str(text.clone())),
        other => Err(format!(
            "a setting's value is a number, true or false, or a string, not {other}"
        )),
    }
}

/// The full id of a demodulator from its short name: `usb` stands for
/// `hugin.demod.usb`.
pub fn demod_id(name: &str) -> String {
    if name.contains('.') {
        name.to_string()
    } else {
        format!("hugin.demod.{}", name.to_lowercase())
    }
}

fn param((desc, value): &(ParamDesc, ParamValue)) -> Value {
    let mut out = json!({
        "id": desc.id,
        "label": desc.label,
        "value": param_value(value),
    });
    let fields = out.as_object_mut().expect("just built as an object");
    if let Some(unit) = &desc.unit {
        fields.insert("unit".into(), json!(unit));
    }
    match &desc.kind {
        ParamKind::Bool => {}
        ParamKind::Int { min, max, step } => {
            fields.insert("range".into(), json!([min, max]));
            fields.insert("step".into(), json!(step));
        }
        ParamKind::Float { min, max, step, .. } => {
            fields.insert("range".into(), json!([min, max]));
            fields.insert("step".into(), json!(step));
        }
        ParamKind::Enum { options } => {
            let values: Vec<&str> = options.iter().map(|(value, _)| value.as_str()).collect();
            fields.insert("options".into(), json!(values));
        }
        ParamKind::Text { max_len } => {
            fields.insert("max_length".into(), json!(max_len));
        }
        ParamKind::Action => {
            fields.insert("action".into(), json!(true));
        }
    }
    if desc.flags.read_only {
        fields.insert("read_only".into(), json!(true));
    }
    out
}

pub fn params(list: &[(ParamDesc, ParamValue)]) -> Value {
    Value::Array(list.iter().map(param).collect())
}

pub fn device(device: &DeviceState) -> Value {
    json!({
        "driver": device.driver,
        "label": device.label,
        "serial": device.serial,
        "center_hz": device.center_hz,
        "sample_rate": device.sample_rate,
        "stream": device.stream.to_string(),
        "sample_rates": device.sample_rates,
        "freq_ranges_hz": device.freq_ranges,
        "params": params(&device.params),
    })
}

pub fn channel(channel: &ChannelState) -> Value {
    json!({
        "id": channel.id.0,
        "freq_hz": channel.freq_hz,
        "demod": channel.demod,
        "status": format!("{:?}", channel.status),
        "passband_hz": [channel.passband.0, channel.passband.1],
        "params": params(&channel.params),
    })
}

pub fn spectrum_config(config: &SpectrumConfig) -> Value {
    json!({
        "fft_size": config.fft_size,
        "window": format!("{:?}", config.window),
        "rows_per_s": config.rows_per_s,
    })
}

fn demod(demod: &DemodDesc) -> Value {
    let presets: Vec<Value> = demod
        .presets
        .iter()
        .map(|preset| {
            let values: serde_json::Map<String, Value> = preset
                .values
                .iter()
                .map(|(id, value)| (id.clone(), param_value(value)))
                .collect();
            json!({ "label": preset.label, "sets": values })
        })
        .collect();
    json!({ "id": demod.id, "name": demod.name, "presets": presets })
}

/// Where the receiver is, or null if the engine has not been told.
pub fn location(location: &Option<hugin_types::Location>) -> Value {
    match location {
        Some(place) => json!({
            "lat_deg": place.lat_deg,
            "lon_deg": place.lon_deg,
            "locator": place.locator(),
        }),
        None => Value::Null,
    }
}

/// Everything about an engine's state.
pub fn state(state: &EngineState, revision: u64, demods: &[DemodDesc]) -> Value {
    json!({
        "revision": revision,
        "device": state.device.as_ref().map(device),
        "spectrum": spectrum_config(&state.spectrum),
        "channels": state.channels.iter().map(channel).collect::<Vec<_>>(),
        "location": location(&state.location),
        "demodulators": demods.iter().map(demod).collect::<Vec<_>>(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_from_json() {
        assert_eq!(to_param_value(&json!(2400)), Ok(ParamValue::Float(2400.0)));
        assert_eq!(to_param_value(&json!(true)), Ok(ParamValue::Bool(true)));
        assert_eq!(
            to_param_value(&json!("sharp")),
            Ok(ParamValue::Str("sharp".into()))
        );
        assert!(to_param_value(&json!([1])).is_err());
        assert!(to_param_value(&Value::Null).is_err());
    }

    #[test]
    fn numbers_are_rounded() {
        assert_eq!(rounded(-12.3456, 1), json!(-12.3));
        assert_eq!(rounded(1234.5, -1), json!(1230.0));
        assert_eq!(rounded(f64::NAN, 1), Value::Null);
    }

    #[test]
    fn short_demodulator_names() {
        assert_eq!(demod_id("USB"), "hugin.demod.usb");
        assert_eq!(demod_id("vendor.demod.x"), "vendor.demod.x");
    }
}
