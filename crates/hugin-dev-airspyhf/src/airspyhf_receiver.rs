use crate::ffi;
use crate::hf_gain::HfGain;
use hugin_device::{
    Capabilities, DeviceError, IqSink, OpenArgs, Receiver, SourceEvent, nearest_in,
};
use hugin_types::{DeviceArgs, ParamDesc, ParamValue};
use num_complex::Complex32;
use std::ffi::{c_int, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};

const DEFAULT_RATE: u32 = 768_000;
const DEFAULT_CENTER_HZ: f64 = 7_100_000.0;

/// The HF input and the VHF input.
const FREQ_RANGES: [(f64, f64); 2] = [(9_000.0, 31_000_000.0), (60_000_000.0, 260_000_000.0)];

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
    gain: HfGain,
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

impl AirspyHfReceiver {
    /// See `AirspyHfDriver` for the arguments.
    pub fn open(args: &DeviceArgs) -> Result<AirspyHfReceiver, DeviceError> {
        let open = OpenArgs::parse(args)?;

        let mut device = std::ptr::null_mut();
        // SAFETY: `device` is a valid place for the handle.
        let code = unsafe {
            match open.serial {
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
            gain: HfGain::default(),
            firmware: String::new(),
        };
        // From here on, dropping `receiver` closes the device.
        receiver.sample_rates = receiver.read_sample_rates()?;
        receiver.firmware = receiver.read_firmware();
        receiver.set_sample_rate(open.rate.unwrap_or(DEFAULT_RATE as f64))?;
        receiver.set_center(open.center.unwrap_or(DEFAULT_CENTER_HZ))?;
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
                ffi::airspyhf_set_hf_agc(self.device, self.gain.agc as u8),
                "set the AGC",
            )?;
            check(
                ffi::airspyhf_set_hf_agc_threshold(self.device, self.gain.agc_high_threshold as u8),
                "set the AGC threshold",
            )?;
            check(
                ffi::airspyhf_set_hf_att(self.device, self.gain.attenuator_steps()),
                "set the attenuator",
            )?;
            check(
                ffi::airspyhf_set_hf_lna(self.device, self.gain.preamp as u8),
                "set the preamplifier",
            )?;
        }
        Ok(())
    }
}

impl Receiver for AirspyHfReceiver {
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            freq_ranges: FREQ_RANGES.to_vec(),
            sample_rates: self.sample_rates.clone(),
            realtime: true,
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
        let tuned = nearest_in(&FREQ_RANGES, hz).expect("there are ranges");
        // SAFETY: a plain control call on an open device.
        check(
            unsafe { ffi::airspyhf_set_freq_double(self.device, tuned) },
            "tune",
        )?;
        self.center_hz = tuned;
        Ok(tuned)
    }

    fn params(&self) -> Vec<(ParamDesc, ParamValue)> {
        self.gain.params()
    }

    fn set_param(&mut self, id: &str, value: &ParamValue) -> Result<ParamValue, DeviceError> {
        // The device is only sent what was taken whole, and a setting it
        // refuses is not kept.
        let mut gain = self.gain;
        let set = gain.set(id, value)?;
        let before = std::mem::replace(&mut self.gain, gain);
        if let Err(err) = self.apply_gain() {
            self.gain = before;
            return Err(err);
        }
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
