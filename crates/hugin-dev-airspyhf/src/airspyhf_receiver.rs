use crate::ffi;
use hugin_device::{Capabilities, DeviceError, IqSink, Receiver, SourceEvent};
use hugin_types::{DeviceArgs, ParamDesc, ParamFlags, ParamKind, ParamValue};
use num_complex::Complex32;
use std::ffi::{c_int, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::str::FromStr;

const DEFAULT_RATE: u32 = 768_000;
const DEFAULT_CENTER_HZ: f64 = 7_100_000.0;

/// The HF input and the VHF input.
const FREQ_RANGES: [(f64, f64); 2] = [(9_000.0, 31_000_000.0), (60_000_000.0, 260_000_000.0)];

/// The attenuator has 6 dB steps.
const ATT_STEP_DB: i64 = 6;
const ATT_MAX_DB: i64 = 48;

const AGC: &str = "agc";
const AGC_THRESHOLD: &str = "agc_threshold";
const ATTENUATOR: &str = "attenuator";
const PREAMP: &str = "preamp";

/// What the USB thread's callback needs; owned through a raw pointer by
/// libairspyhf while streaming.
struct CallbackContext {
    sink: Box<dyn IqSink>,
}

/// Called by libairspyhf on its USB thread for every block of samples.
unsafe extern "C" fn on_samples(transfer: *mut ffi::Transfer) -> c_int {
    // SAFETY: libairspyhf passes a valid transfer whose `ctx` is the pointer
    // given to `airspyhf_start`, which stays alive until after
    // `airspyhf_stop` has joined this thread.
    let (transfer, context) =
        unsafe { (&*transfer, &mut *((*transfer).ctx as *mut CallbackContext)) };
    if transfer.samples.is_null() || transfer.sample_count <= 0 {
        return 0;
    }
    // A panic must not unwind into C; stop the stream instead.
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: `samples` is not null and points to `sample_count` pairs
        // of floats, the layout of `Complex32`.
        let samples = unsafe {
            std::slice::from_raw_parts(
                transfer.samples as *const Complex32,
                transfer.sample_count as usize,
            )
        };
        context.sink.push(samples, transfer.dropped_samples);
    }));
    if outcome.is_ok() {
        return 0;
    }
    // Returning an error ends the stream; the engine is told why, if the
    // sink is still able to.
    let _ = catch_unwind(AssertUnwindSafe(|| {
        context.sink.event(SourceEvent::DeviceGone(
            "the Airspy HF+ sample handler failed".into(),
        ));
    }));
    -1
}

/// One open Airspy HF+.
pub struct AirspyHfReceiver {
    device: *mut ffi::Device,
    /// Set while streaming.
    context: *mut CallbackContext,
    sample_rates: Vec<f64>,
    sample_rate: u32,
    center_hz: f64,
    agc: bool,
    agc_high_threshold: bool,
    attenuation_db: i64,
    preamp: bool,
    firmware: String,
}

// SAFETY: the device handle is only used through `&mut self` or `&self`
// methods of this type, never concurrently, and libairspyhf does not tie a
// handle to the thread that opened it.
unsafe impl Send for AirspyHfReceiver {}

fn check(code: c_int, what: &str) -> Result<(), DeviceError> {
    if code == ffi::AIRSPYHF_SUCCESS {
        Ok(())
    } else {
        Err(DeviceError::Backend(format!(
            "Airspy HF+: could not {what} (error {code})"
        )))
    }
}

fn parse<T: FromStr>(key: &str, value: &str) -> Result<T, DeviceError> {
    value.parse().map_err(|_| DeviceError::InvalidArg {
        key: key.to_string(),
        reason: format!("cannot parse '{value}'"),
    })
}

impl AirspyHfReceiver {
    /// See `AirspyHfDriver` for the arguments.
    pub fn open(args: &DeviceArgs) -> Result<AirspyHfReceiver, DeviceError> {
        let (mut serial, mut rate, mut center) = (None, DEFAULT_RATE as f64, DEFAULT_CENTER_HZ);
        for (key, value) in &args.args {
            match key.as_str() {
                "serial" => {
                    serial = Some(u64::from_str_radix(value, 16).map_err(|_| {
                        DeviceError::InvalidArg {
                            key: key.clone(),
                            reason: format!("'{value}' is not a hexadecimal serial number"),
                        }
                    })?)
                }
                "rate" => rate = parse(key, value)?,
                "center" => center = parse(key, value)?,
                _ => {
                    return Err(DeviceError::InvalidArg {
                        key: key.clone(),
                        reason: "unknown argument".into(),
                    });
                }
            }
        }

        let mut device = std::ptr::null_mut();
        // SAFETY: `device` is a valid place for the handle.
        let code = unsafe {
            match serial {
                Some(serial) => ffi::airspyhf_open_sn(&mut device, serial),
                None => ffi::airspyhf_open(&mut device),
            }
        };
        if code != ffi::AIRSPYHF_SUCCESS || device.is_null() {
            return Err(DeviceError::NotFound(
                "no Airspy HF+ could be opened; is it plugged in, free, and are you allowed to use it?"
                    .into(),
            ));
        }

        let mut receiver = AirspyHfReceiver {
            device,
            context: std::ptr::null_mut(),
            sample_rates: Vec::new(),
            sample_rate: 0,
            center_hz: 0.0,
            agc: true,
            agc_high_threshold: false,
            attenuation_db: 0,
            preamp: false,
            firmware: String::new(),
        };
        // From here on, dropping `receiver` closes the device.
        receiver.sample_rates = receiver.read_sample_rates()?;
        receiver.firmware = receiver.read_firmware();
        receiver.set_sample_rate(rate)?;
        receiver.set_center(center)?;
        receiver.apply_gain()?;
        Ok(receiver)
    }

    fn read_sample_rates(&self) -> Result<Vec<f64>, DeviceError> {
        let mut count = 0u32;
        // SAFETY: with a length of zero the library writes the number of
        // rates into the one element given.
        check(
            unsafe { ffi::airspyhf_get_samplerates(self.device, &mut count, 0) },
            "read the sample rates",
        )?;
        let mut rates = vec![0u32; count as usize];
        // SAFETY: the buffer holds `count` rates.
        check(
            unsafe { ffi::airspyhf_get_samplerates(self.device, rates.as_mut_ptr(), count) },
            "read the sample rates",
        )?;
        let mut rates: Vec<f64> = rates.into_iter().map(f64::from).collect();
        rates.sort_by(f64::total_cmp);
        Ok(rates)
    }

    fn read_firmware(&self) -> String {
        let mut buffer = [0u8; 64];
        // SAFETY: the buffer is as long as the length passed.
        let code = unsafe {
            ffi::airspyhf_version_string_read(
                self.device,
                buffer.as_mut_ptr().cast(),
                buffer.len() as u8,
            )
        };
        if code != ffi::AIRSPYHF_SUCCESS {
            return String::new();
        }
        let end = buffer
            .iter()
            .position(|&byte| byte == 0)
            .unwrap_or(buffer.len());
        String::from_utf8_lossy(&buffer[..end]).trim().to_string()
    }

    /// Firmware version reported by the device.
    pub fn firmware(&self) -> &str {
        &self.firmware
    }

    /// Sends all gain settings to the device.
    fn apply_gain(&mut self) -> Result<(), DeviceError> {
        // SAFETY: plain control calls on an open device.
        unsafe {
            check(
                ffi::airspyhf_set_hf_agc(self.device, self.agc as u8),
                "set the AGC",
            )?;
            check(
                ffi::airspyhf_set_hf_agc_threshold(self.device, self.agc_high_threshold as u8),
                "set the AGC threshold",
            )?;
            check(
                ffi::airspyhf_set_hf_att(self.device, (self.attenuation_db / ATT_STEP_DB) as u8),
                "set the attenuator",
            )?;
            check(
                ffi::airspyhf_set_hf_lna(self.device, self.preamp as u8),
                "set the preamplifier",
            )?;
        }
        Ok(())
    }
}

fn gain_param(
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

fn threshold_name(high: bool) -> &'static str {
    if high { "high" } else { "low" }
}

impl Receiver for AirspyHfReceiver {
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            freq_ranges: FREQ_RANGES.to_vec(),
            sample_rates: self.sample_rates.clone(),
            realtime: true,
            tunable: true,
        }
    }

    fn sample_rate(&self) -> f64 {
        self.sample_rate as f64
    }

    fn set_sample_rate(&mut self, hz: f64) -> Result<f64, DeviceError> {
        if self.is_streaming() {
            return Err(DeviceError::Streaming);
        }
        if !self.sample_rates.contains(&hz) {
            return Err(DeviceError::Unsupported(format!("sample rate {hz} Hz")));
        }
        // SAFETY: a plain control call on an open device.
        check(
            unsafe { ffi::airspyhf_set_samplerate(self.device, hz as u32) },
            "set the sample rate",
        )?;
        self.sample_rate = hz as u32;
        Ok(hz)
    }

    fn center(&self) -> f64 {
        self.center_hz
    }

    fn set_center(&mut self, hz: f64) -> Result<f64, DeviceError> {
        if !hz.is_finite() {
            return Err(DeviceError::Unsupported(format!(
                "centre frequency {hz} Hz"
            )));
        }
        // The nearest frequency one of the two inputs covers.
        let tuned = FREQ_RANGES
            .iter()
            .map(|&(lo, hi)| hz.clamp(lo, hi))
            .min_by(|a, b| (a - hz).abs().total_cmp(&(b - hz).abs()))
            .expect("there are ranges");
        // SAFETY: a plain control call on an open device.
        check(
            unsafe { ffi::airspyhf_set_freq_double(self.device, tuned) },
            "tune",
        )?;
        self.center_hz = tuned;
        Ok(tuned)
    }

    fn params(&self) -> Vec<(ParamDesc, ParamValue)> {
        let thresholds = vec![
            ("low".to_string(), "Low".to_string()),
            ("high".to_string(), "High".to_string()),
        ];
        vec![
            (
                gain_param(AGC, "HF AGC", ParamKind::Bool, ParamValue::Bool(true), None),
                ParamValue::Bool(self.agc),
            ),
            (
                gain_param(
                    AGC_THRESHOLD,
                    "HF AGC threshold",
                    ParamKind::Enum {
                        options: thresholds,
                    },
                    ParamValue::Str("low".into()),
                    None,
                ),
                ParamValue::Str(threshold_name(self.agc_high_threshold).into()),
            ),
            (
                gain_param(
                    ATTENUATOR,
                    "HF attenuator (AGC off)",
                    ParamKind::Int {
                        min: 0,
                        max: ATT_MAX_DB,
                        step: ATT_STEP_DB,
                    },
                    ParamValue::Int(0),
                    Some("dB"),
                ),
                ParamValue::Int(self.attenuation_db),
            ),
            (
                gain_param(
                    PREAMP,
                    "HF preamplifier",
                    ParamKind::Bool,
                    ParamValue::Bool(false),
                    None,
                ),
                ParamValue::Bool(self.preamp),
            ),
        ]
    }

    fn set_param(&mut self, id: &str, value: &ParamValue) -> Result<ParamValue, DeviceError> {
        let invalid = |reason: &str| DeviceError::InvalidValue {
            id: id.to_string(),
            reason: reason.into(),
        };
        let set = match id {
            AGC => {
                self.agc = value
                    .as_bool()
                    .ok_or_else(|| invalid("expected on or off"))?;
                ParamValue::Bool(self.agc)
            }
            AGC_THRESHOLD => {
                self.agc_high_threshold = match value.as_str() {
                    Some("low") => false,
                    Some("high") => true,
                    _ => return Err(invalid("expected 'low' or 'high'")),
                };
                ParamValue::Str(threshold_name(self.agc_high_threshold).into())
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
                ParamValue::Int(self.attenuation_db)
            }
            PREAMP => {
                self.preamp = value
                    .as_bool()
                    .ok_or_else(|| invalid("expected on or off"))?;
                ParamValue::Bool(self.preamp)
            }
            _ => return Err(DeviceError::UnknownParam(id.to_string())),
        };
        self.apply_gain()?;
        Ok(set)
    }

    fn start(&mut self, sink: Box<dyn IqSink>) -> Result<(), DeviceError> {
        if !self.context.is_null() {
            return Err(DeviceError::Streaming);
        }
        let context = Box::into_raw(Box::new(CallbackContext { sink }));
        // SAFETY: `context` stays valid until `stop` reclaims it, which is
        // after libairspyhf has stopped calling `on_samples`.
        let code = unsafe { ffi::airspyhf_start(self.device, on_samples, context as *mut c_void) };
        if code != ffi::AIRSPYHF_SUCCESS {
            // SAFETY: the library did not take the pointer.
            drop(unsafe { Box::from_raw(context) });
            return check(code, "start streaming");
        }
        self.context = context;
        Ok(())
    }

    fn stop(&mut self) -> Result<(), DeviceError> {
        if self.context.is_null() {
            return Err(DeviceError::NotStreaming);
        }
        // SAFETY: an open device. The call returns after the USB threads
        // have been joined, so the callback is not running afterwards.
        let code = unsafe { ffi::airspyhf_stop(self.device) };
        // SAFETY: the pointer came from `Box::into_raw` in `start` and
        // nothing uses it any more.
        drop(unsafe { Box::from_raw(self.context) });
        self.context = std::ptr::null_mut();
        check(code, "stop streaming")
    }

    fn is_streaming(&self) -> bool {
        // SAFETY: a plain query on an open device.
        !self.context.is_null() && unsafe { ffi::airspyhf_is_streaming(self.device) } != 0
    }
}

impl Drop for AirspyHfReceiver {
    fn drop(&mut self) {
        let _ = self.stop();
        // SAFETY: the handle was opened in `open` and is not used again.
        unsafe {
            ffi::airspyhf_close(self.device);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AirspyHfDriver;
    use hugin_device::Driver;

    #[test]
    fn bad_arguments_are_refused_before_touching_hardware() {
        let bad_serial = DeviceArgs::new("airspyhf").with("serial", "not-hex");
        assert!(matches!(
            AirspyHfReceiver::open(&bad_serial),
            Err(DeviceError::InvalidArg { .. })
        ));
        let unknown = DeviceArgs::new("airspyhf").with("gain", "3");
        assert!(matches!(
            AirspyHfReceiver::open(&unknown),
            Err(DeviceError::InvalidArg { .. })
        ));
    }

    /// Needs an Airspy HF+ on USB: `cargo test -p hugin-dev-airspyhf -- --ignored`.
    #[test]
    #[ignore]
    fn hardware_opens_tunes_and_reports_settings() {
        let found = AirspyHfDriver.enumerate().unwrap();
        assert!(!found.is_empty(), "no Airspy HF+ found");

        let mut receiver = AirspyHfReceiver::open(&found[0].args).unwrap();
        assert_eq!(receiver.sample_rate(), 768_000.0);
        assert!(receiver.capabilities().sample_rates.contains(&768_000.0));
        assert!(!receiver.firmware().is_empty());

        assert_eq!(receiver.set_center(14_200_000.0), Ok(14_200_000.0));
        // Between the HF and VHF inputs: the nearest edge.
        assert_eq!(receiver.set_center(40_000_000.0), Ok(31_000_000.0));

        assert_eq!(
            receiver.set_param("attenuator", &ParamValue::Float(13.0)),
            Ok(ParamValue::Int(12))
        );
        assert_eq!(
            receiver.set_param("agc", &ParamValue::Bool(false)),
            Ok(ParamValue::Bool(false))
        );
        assert_eq!(receiver.params().len(), 4);
        assert!(!receiver.is_streaming());
    }
}
