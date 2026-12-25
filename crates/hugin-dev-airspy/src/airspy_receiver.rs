use crate::ffi;
use crate::{Gain, GainCall};
use hugin_device::{Capabilities, DeviceError, IqSink, Receiver, SourceEvent};
use hugin_types::{DeviceArgs, ParamDesc, ParamFlags, ParamKind, ParamValue};
use num_complex::Complex32;
use std::ffi::{c_int, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::str::FromStr;

const DEFAULT_RATE: f64 = 2_500_000.0;
/// 7.1 MHz behind a converter with a 125 MHz oscillator.
const DEFAULT_CENTER_HZ: f64 = 132_100_000.0;

/// What the R820T2 tuner covers.
const FREQ_RANGE: (f64, f64) = (24_000_000.0, 1_800_000_000.0);

const BIAS_TEE: &str = "bias_tee";
const PACKING: &str = "packing";

/// What the callback needs; owned through a raw pointer by libairspy while
/// streaming.
struct CallbackContext {
    sink: Box<dyn IqSink>,
}

/// Called by libairspy on its consumer thread for every block of samples.
unsafe extern "C" fn on_samples(transfer: *mut ffi::Transfer) -> c_int {
    // SAFETY: libairspy passes a valid transfer whose `ctx` is the pointer
    // given to `airspy_start_rx`, which stays alive until after
    // `airspy_stop_rx` has joined this thread.
    let (transfer, context) =
        unsafe { (&*transfer, &mut *((*transfer).ctx as *mut CallbackContext)) };
    if transfer.samples.is_null()
        || transfer.sample_count <= 0
        || transfer.sample_type != ffi::SAMPLE_FLOAT32_IQ
    {
        return 0;
    }
    // A panic must not unwind into C; stop the stream instead.
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: `samples` is not null and, the sample type being float
        // IQ, points to `sample_count` pairs of floats, the layout of
        // `Complex32`.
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
            "the Airspy sample handler failed".into(),
        ));
    }));
    -1
}

/// One open Airspy R2 or Mini.
pub struct AirspyReceiver {
    device: *mut ffi::Device,
    /// Set while streaming.
    context: *mut CallbackContext,
    sample_rates: Vec<f64>,
    sample_rate: f64,
    center_hz: f64,
    gain: Gain,
    bias_tee: bool,
    packing: bool,
    firmware: String,
}

// SAFETY: the device handle is only used through `&mut self` or `&self`
// methods of this type, never concurrently, and libairspy does not tie a
// handle to the thread that opened it.
unsafe impl Send for AirspyReceiver {}

fn check(code: c_int, what: &str) -> Result<(), DeviceError> {
    if code == ffi::AIRSPY_SUCCESS {
        Ok(())
    } else {
        Err(DeviceError::Backend(format!(
            "Airspy: could not {what} (error {code})"
        )))
    }
}

fn parse<T: FromStr>(key: &str, value: &str) -> Result<T, DeviceError> {
    value.parse().map_err(|_| DeviceError::InvalidArg {
        key: key.to_string(),
        reason: format!("cannot parse '{value}'"),
    })
}

/// The rate a device is opened with when none is asked for: the usual one
/// if it has it (an R2), else its lowest (a Mini has 3 and 6 MS/s).
fn default_rate(rates: &[f64]) -> f64 {
    if rates.contains(&DEFAULT_RATE) {
        DEFAULT_RATE
    } else {
        rates.iter().copied().fold(f64::INFINITY, f64::min)
    }
}

fn advanced(id: &str, label: &str, live: bool) -> ParamDesc {
    ParamDesc {
        id: id.into(),
        label: label.into(),
        group: None,
        kind: ParamKind::Bool,
        default: ParamValue::Bool(false),
        unit: None,
        flags: ParamFlags {
            live,
            advanced: true,
            ..ParamFlags::default()
        },
        role: None,
    }
}

impl AirspyReceiver {
    /// See `AirspyDriver` for the arguments.
    pub fn open(args: &DeviceArgs) -> Result<AirspyReceiver, DeviceError> {
        let (mut serial, mut rate, mut center) = (None, None, DEFAULT_CENTER_HZ);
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
                "rate" => rate = Some(parse::<f64>(key, value)?),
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
                Some(serial) => ffi::airspy_open_sn(&mut device, serial),
                None => ffi::airspy_open(&mut device),
            }
        };
        if code != ffi::AIRSPY_SUCCESS || device.is_null() {
            return Err(DeviceError::NotFound(
                "no Airspy could be opened; is it plugged in, free, and are you allowed to use it?"
                    .into(),
            ));
        }

        let mut receiver = AirspyReceiver {
            device,
            context: std::ptr::null_mut(),
            sample_rates: Vec::new(),
            sample_rate: 0.0,
            center_hz: 0.0,
            gain: Gain::default(),
            bias_tee: false,
            packing: false,
            firmware: String::new(),
        };
        // From here on, dropping `receiver` closes the device.
        receiver.sample_rates = receiver.read_sample_rates()?;
        receiver.firmware = receiver.read_firmware();
        // The library converts what the ADC gives to complex floats.
        // SAFETY: a plain control call on an open device.
        check(
            unsafe { ffi::airspy_set_sample_type(receiver.device, ffi::SAMPLE_FLOAT32_IQ) },
            "ask for complex float samples",
        )?;
        receiver.set_sample_rate(rate.unwrap_or_else(|| default_rate(&receiver.sample_rates)))?;
        receiver.set_center(center)?;
        receiver.apply_gain()?;
        // A device left with the bias tee on by another program would put
        // DC on the antenna socket unasked, and one left packing would
        // send what the library does not expect. Firmware too old to know
        // of either has neither on: its refusal is no reason not to open.
        // SAFETY: plain control calls on an open device.
        unsafe {
            ffi::airspy_set_rf_bias(receiver.device, 0);
            ffi::airspy_set_packing(receiver.device, 0);
        }
        Ok(receiver)
    }

    fn read_sample_rates(&self) -> Result<Vec<f64>, DeviceError> {
        let mut count = 0u32;
        // SAFETY: with a length of zero the library writes the number of
        // rates into the one element given.
        check(
            unsafe { ffi::airspy_get_samplerates(self.device, &mut count, 0) },
            "read the sample rates",
        )?;
        let mut rates = vec![0u32; count as usize];
        // SAFETY: the buffer holds `count` rates.
        check(
            unsafe { ffi::airspy_get_samplerates(self.device, rates.as_mut_ptr(), count) },
            "read the sample rates",
        )?;
        let mut rates: Vec<f64> = rates.into_iter().map(f64::from).collect();
        rates.sort_by(f64::total_cmp);
        Ok(rates)
    }

    fn read_firmware(&self) -> String {
        let mut buffer = [0u8; 128];
        // SAFETY: the buffer is as long as the length passed.
        let code = unsafe {
            ffi::airspy_version_string_read(
                self.device,
                buffer.as_mut_ptr().cast(),
                buffer.len() as u8,
            )
        };
        if code != ffi::AIRSPY_SUCCESS {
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

    /// Sends the gain settings to the device.
    fn apply_gain(&mut self) -> Result<(), DeviceError> {
        let device = self.device;
        for call in self.gain.calls() {
            // SAFETY: plain control calls on an open device.
            let (code, what) = unsafe {
                match call {
                    GainCall::Linearity(step) => {
                        (ffi::airspy_set_linearity_gain(device, step), "set the gain")
                    }
                    GainCall::Sensitivity(step) => (
                        ffi::airspy_set_sensitivity_gain(device, step),
                        "set the gain",
                    ),
                    GainCall::Lna(step) => {
                        (ffi::airspy_set_lna_gain(device, step), "set the LNA gain")
                    }
                    GainCall::Mixer(step) => (
                        ffi::airspy_set_mixer_gain(device, step),
                        "set the mixer gain",
                    ),
                    GainCall::Vga(step) => {
                        (ffi::airspy_set_vga_gain(device, step), "set the VGA gain")
                    }
                    GainCall::LnaAgc(on) => {
                        (ffi::airspy_set_lna_agc(device, on as u8), "set the LNA AGC")
                    }
                    GainCall::MixerAgc(on) => (
                        ffi::airspy_set_mixer_agc(device, on as u8),
                        "set the mixer AGC",
                    ),
                }
            };
            check(code, what)?;
        }
        Ok(())
    }
}

impl Receiver for AirspyReceiver {
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            freq_ranges: vec![FREQ_RANGE],
            sample_rates: self.sample_rates.clone(),
            realtime: true,
            tunable: true,
        }
    }

    fn sample_rate(&self) -> f64 {
        self.sample_rate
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
            unsafe { ffi::airspy_set_samplerate(self.device, hz as u32) },
            "set the sample rate",
        )?;
        self.sample_rate = hz;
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
        // The tuner is set in whole hertz.
        let tuned = hz.clamp(FREQ_RANGE.0, FREQ_RANGE.1).round();
        // SAFETY: a plain control call on an open device.
        check(
            unsafe { ffi::airspy_set_freq(self.device, tuned as u32) },
            "tune",
        )?;
        self.center_hz = tuned;
        Ok(tuned)
    }

    fn params(&self) -> Vec<(ParamDesc, ParamValue)> {
        let mut params = self.gain.params();
        params.push((
            advanced(BIAS_TEE, "Bias tee (DC on the antenna socket)", true),
            ParamValue::Bool(self.bias_tee),
        ));
        params.push((
            advanced(PACKING, "Packed samples over USB (while stopped)", false),
            ParamValue::Bool(self.packing),
        ));
        params
    }

    fn set_param(&mut self, id: &str, value: &ParamValue) -> Result<ParamValue, DeviceError> {
        if Gain::has(id) {
            // The device is only sent what was taken whole: a refused
            // value leaves the settings as they were.
            let mut gain = self.gain;
            let set = gain.set(id, value)?;
            let before = std::mem::replace(&mut self.gain, gain);
            if let Err(err) = self.apply_gain() {
                self.gain = before;
                return Err(err);
            }
            return Ok(set);
        }
        let on = |id: &str| {
            value.as_bool().ok_or_else(|| DeviceError::InvalidValue {
                id: id.to_string(),
                reason: "expected on or off".into(),
            })
        };
        match id {
            BIAS_TEE => {
                let on = on(id)?;
                // SAFETY: a plain control call on an open device.
                check(
                    unsafe { ffi::airspy_set_rf_bias(self.device, on as u8) },
                    "set the bias tee",
                )?;
                self.bias_tee = on;
                Ok(ParamValue::Bool(on))
            }
            PACKING => {
                let on = on(id)?;
                // The library refuses it while samples are on their way.
                if self.is_streaming() {
                    return Err(DeviceError::Streaming);
                }
                // SAFETY: a plain control call on an open device.
                check(
                    unsafe { ffi::airspy_set_packing(self.device, on as u8) },
                    "set packing",
                )?;
                self.packing = on;
                Ok(ParamValue::Bool(on))
            }
            _ => Err(DeviceError::UnknownParam(id.to_string())),
        }
    }

    fn start(&mut self, sink: Box<dyn IqSink>) -> Result<(), DeviceError> {
        if !self.context.is_null() {
            return Err(DeviceError::Streaming);
        }
        let context = Box::into_raw(Box::new(CallbackContext { sink }));
        // SAFETY: `context` stays valid until `stop` reclaims it, which is
        // after libairspy has stopped calling `on_samples`.
        let code = unsafe { ffi::airspy_start_rx(self.device, on_samples, context as *mut c_void) };
        if code != ffi::AIRSPY_SUCCESS {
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
        // SAFETY: an open device. The call returns after the library's
        // threads have been joined, so the callback is not running
        // afterwards.
        let code = unsafe { ffi::airspy_stop_rx(self.device) };
        // SAFETY: the pointer came from `Box::into_raw` in `start` and
        // nothing uses it any more.
        drop(unsafe { Box::from_raw(self.context) });
        self.context = std::ptr::null_mut();
        check(code, "stop streaming")
    }

    fn is_streaming(&self) -> bool {
        // SAFETY: a plain query on an open device.
        !self.context.is_null() && unsafe { ffi::airspy_is_streaming(self.device) } != 0
    }
}

impl Drop for AirspyReceiver {
    fn drop(&mut self) {
        let _ = self.stop();
        // SAFETY: the handle was opened in `open` and is not used again.
        unsafe {
            ffi::airspy_close(self.device);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AirspyDriver;
    use hugin_device::Driver;

    #[test]
    fn the_rate_not_asked_for_is_one_the_device_has() {
        // An R2.
        assert_eq!(default_rate(&[2_500_000.0, 10_000_000.0]), 2_500_000.0);
        // A Mini has no 2.5 MS/s: its lowest.
        assert_eq!(default_rate(&[3_000_000.0, 6_000_000.0]), 3_000_000.0);
    }

    #[test]
    fn bad_arguments_are_refused_before_touching_hardware() {
        for bad in [
            "airspy,bogus=1",
            "airspy,rate=abc",
            "airspy,serial=xyz",
            "airspy,center=x",
        ] {
            let args: DeviceArgs = bad.parse().unwrap();
            assert!(
                matches!(
                    AirspyReceiver::open(&args),
                    Err(DeviceError::InvalidArg { .. })
                ),
                "{bad}"
            );
        }
    }

    /// Needs an Airspy R2 or Mini on USB: `cargo test -p hugin-dev-airspy -- --ignored`.
    #[test]
    #[ignore]
    fn hardware_opens_tunes_and_reports_settings() {
        let found = AirspyDriver.enumerate().unwrap();
        assert!(!found.is_empty(), "no Airspy found");

        let mut receiver = AirspyReceiver::open(&found[0].args).unwrap();
        assert_eq!(receiver.sample_rate(), 2_500_000.0);
        assert!(receiver.capabilities().sample_rates.contains(&2_500_000.0));
        assert!(!receiver.firmware().is_empty());

        assert_eq!(receiver.set_center(132_100_000.4), Ok(132_100_000.0));
        // Below what the tuner reaches: its lowest frequency.
        assert_eq!(receiver.set_center(10_000_000.0), Ok(24_000_000.0));

        assert_eq!(
            receiver.set_param("gain", &ParamValue::Int(40)),
            Ok(ParamValue::Int(21))
        );
        assert_eq!(
            receiver.set_param("gain_mode", &ParamValue::Str("manual".into())),
            Ok(ParamValue::Str("manual".into()))
        );
        assert_eq!(receiver.params().len(), 9);
        assert!(!receiver.is_streaming());
        // The engine lists the devices while one is open, to name it.
        assert!(!AirspyDriver.enumerate().unwrap().is_empty());
    }
}
