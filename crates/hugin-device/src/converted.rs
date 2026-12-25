use crate::{Capabilities, DeviceError, IqSink, Receiver};
use hugin_types::{DeviceArgs, ParamDesc, ParamFlags, ParamKind, ParamValue};

/// A receiver behind a frequency converter that adds its oscillator's
/// frequency to what the antenna delivers, such as a shortwave up-converter
/// before a VHF tuner.
///
/// Every frequency it takes and gives is the antenna's: the tuner is set
/// `lo` higher. Only a converter that adds is handled; one that mirrors
/// the band (an oscillator above the signal, the difference taken) would
/// need the spectrum turned around as well.
pub struct Converted {
    inner: Box<dyn Receiver>,
    lo_hz: f64,
    /// The oscillator frequency the device was opened with.
    default_lo_hz: f64,
}

/// The highest oscillator frequency taken.
const LO_MAX: f64 = 2e9;

impl Converted {
    /// The device argument that puts a receiver behind a converter: the
    /// oscillator's frequency in Hz.
    pub const LO_ARG: &str = "lo";
    /// The setting that corrects the oscillator's frequency afterwards.
    pub const LO_PARAM: &str = "converter_lo";

    /// Where the antenna is tuned when no centre is asked for: the tuner's
    /// own default would be an arbitrary place behind the converter.
    pub const DEFAULT_CENTER_HZ: f64 = 7_100_000.0;

    /// Puts an open receiver behind a converter. Refused when the tuner
    /// reaches nothing above the oscillator, as nothing would be left to
    /// receive.
    pub fn new(inner: Box<dyn Receiver>, lo_hz: f64) -> Result<Converted, DeviceError> {
        let mut converted = Converted {
            inner,
            lo_hz,
            default_lo_hz: lo_hz,
        };
        if converted.capabilities().freq_ranges.is_empty() {
            return Err(DeviceError::InvalidArg {
                key: Self::LO_ARG.to_string(),
                reason: format!("the receiver tunes nothing above {lo_hz} Hz"),
            });
        }
        // A tuner standing below the oscillator would be at a frequency
        // the antenna does not have.
        let center = converted.center();
        if converted.in_range(center) != center {
            converted.set_center(center)?;
        }
        Ok(converted)
    }

    /// The frequency nearest `hz` that the antenna can be tuned to.
    fn in_range(&self, hz: f64) -> f64 {
        self.capabilities()
            .freq_ranges
            .iter()
            .map(|&(low, high)| hz.clamp(low, high))
            .min_by(|a, b| (a - hz).abs().total_cmp(&(b - hz).abs()))
            .unwrap_or(hz)
    }

    /// Takes `lo` out of a device's arguments. What is left is for the
    /// driver, with `center`, which was the antenna's, made the tuner's.
    pub fn split_args(args: &DeviceArgs) -> Result<(DeviceArgs, Option<f64>), DeviceError> {
        let Some(text) = args.get(Self::LO_ARG) else {
            return Ok((args.clone(), None));
        };
        let invalid = |key: &str, reason: String| DeviceError::InvalidArg {
            key: key.to_string(),
            reason,
        };
        let lo_hz = text
            .parse::<f64>()
            .ok()
            .filter(|lo| lo.is_finite() && *lo > 0.0 && *lo <= LO_MAX)
            .ok_or_else(|| {
                invalid(
                    Self::LO_ARG,
                    format!("'{text}' is not a converter's oscillator frequency in Hz"),
                )
            })?;

        let mut inner = DeviceArgs::new(args.driver.clone());
        if args.get("center").is_none() {
            inner = inner.with("center", (Self::DEFAULT_CENTER_HZ + lo_hz).to_string());
        }
        for (key, value) in &args.args {
            if key == Self::LO_ARG {
                continue;
            }
            if key == "center" {
                let antenna_hz = value.parse::<f64>().map_err(|_| {
                    invalid("center", format!("'{value}' is not a frequency in Hz"))
                })?;
                inner = inner.with(key.clone(), (antenna_hz + lo_hz).to_string());
            } else {
                inner = inner.with(key.clone(), value.clone());
            }
        }
        Ok((inner, Some(lo_hz)))
    }

    fn lo_desc(&self) -> ParamDesc {
        ParamDesc {
            id: Self::LO_PARAM.to_string(),
            label: "Converter LO (added to the antenna's)".to_string(),
            group: Some("converter".to_string()),
            kind: ParamKind::Float {
                min: 0.0,
                max: LO_MAX,
                step: 1.0,
                log: false,
            },
            default: ParamValue::Float(self.default_lo_hz),
            unit: Some("Hz".to_string()),
            flags: ParamFlags {
                live: true,
                ..ParamFlags::default()
            },
            role: None,
        }
    }

    /// Moves the tuner so that the antenna's frequency stays where it was
    /// when the oscillator turns out to be elsewhere.
    fn set_lo(&mut self, value: &ParamValue) -> Result<ParamValue, DeviceError> {
        let lo_hz = value
            .as_float()
            .filter(|lo| lo.is_finite() && *lo > 0.0 && *lo <= LO_MAX)
            // Something must be left for the tuner above the oscillator.
            .filter(|lo| {
                let ranges = self.inner.capabilities().freq_ranges;
                ranges.iter().any(|&(_, high)| high > *lo)
            })
            .ok_or_else(|| DeviceError::InvalidValue {
                id: Self::LO_PARAM.to_string(),
                reason: "not an oscillator frequency below the top of what the receiver tunes"
                    .into(),
            })?;
        let antenna_hz = self.center();
        self.inner.set_center(antenna_hz + lo_hz)?;
        self.lo_hz = lo_hz;
        Ok(ParamValue::Float(lo_hz))
    }
}

impl Receiver for Converted {
    fn capabilities(&self) -> Capabilities {
        let mut capabilities = self.inner.capabilities();
        capabilities.freq_ranges = capabilities
            .freq_ranges
            .into_iter()
            .filter(|&(_, high)| high > self.lo_hz)
            .map(|(low, high)| ((low - self.lo_hz).max(0.0), high - self.lo_hz))
            .collect();
        capabilities
    }

    fn sample_rate(&self) -> f64 {
        self.inner.sample_rate()
    }

    fn set_sample_rate(&mut self, hz: f64) -> Result<f64, DeviceError> {
        self.inner.set_sample_rate(hz)
    }

    fn center(&self) -> f64 {
        self.inner.center() - self.lo_hz
    }

    fn set_center(&mut self, hz: f64) -> Result<f64, DeviceError> {
        if !hz.is_finite() {
            return Err(DeviceError::Unsupported(format!(
                "centre frequency {hz} Hz"
            )));
        }
        // The tuner goes below the oscillator, the antenna not below 0.
        let hz = self.in_range(hz);
        Ok(self.inner.set_center(hz + self.lo_hz)? - self.lo_hz)
    }

    fn params(&self) -> Vec<(ParamDesc, ParamValue)> {
        let mut params = self.inner.params();
        params.push((self.lo_desc(), ParamValue::Float(self.lo_hz)));
        params
    }

    fn set_param(&mut self, id: &str, value: &ParamValue) -> Result<ParamValue, DeviceError> {
        if id == Self::LO_PARAM {
            self.set_lo(value)
        } else {
            self.inner.set_param(id, value)
        }
    }

    fn start(&mut self, sink: Box<dyn IqSink>) -> Result<(), DeviceError> {
        self.inner.start(sink)
    }

    fn stop(&mut self) -> Result<(), DeviceError> {
        self.inner.stop()
    }

    fn is_streaming(&self) -> bool {
        self.inner.is_streaming()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Capabilities, DeviceError, IqSink, Receiver};
    use hugin_types::{DeviceArgs, ParamDesc, ParamValue};

    /// A tuner for 24 to 1800 MHz that tunes in whole hertz.
    struct Fake {
        center: f64,
    }

    impl Fake {
        fn at(center: f64) -> Fake {
            Fake { center }
        }
    }

    impl Receiver for Fake {
        fn capabilities(&self) -> Capabilities {
            Capabilities {
                freq_ranges: vec![(24e6, 1800e6)],
                sample_rates: vec![2.5e6],
                realtime: true,
                tunable: true,
            }
        }
        fn sample_rate(&self) -> f64 {
            2.5e6
        }
        fn set_sample_rate(&mut self, hz: f64) -> Result<f64, DeviceError> {
            Ok(hz)
        }
        fn center(&self) -> f64 {
            self.center
        }
        fn set_center(&mut self, hz: f64) -> Result<f64, DeviceError> {
            self.center = hz.clamp(24e6, 1800e6).round();
            Ok(self.center)
        }
        fn params(&self) -> Vec<(ParamDesc, ParamValue)> {
            Vec::new()
        }
        fn set_param(&mut self, id: &str, _: &ParamValue) -> Result<ParamValue, DeviceError> {
            Err(DeviceError::UnknownParam(id.to_string()))
        }
        fn start(&mut self, _: Box<dyn IqSink>) -> Result<(), DeviceError> {
            Ok(())
        }
        fn stop(&mut self) -> Result<(), DeviceError> {
            Ok(())
        }
        fn is_streaming(&self) -> bool {
            false
        }
    }

    fn converted() -> Converted {
        Converted::new(Box::new(Fake::at(132.1e6)), 125e6).unwrap()
    }

    #[test]
    fn frequencies_are_the_antennas() {
        let mut rx = converted();
        assert_eq!(rx.center(), 7.1e6);
        assert_eq!(rx.set_center(14.2e6).unwrap(), 14.2e6);
        assert_eq!(rx.capabilities().freq_ranges, vec![(0.0, 1675e6)]);
    }

    #[test]
    fn a_frequency_out_of_range_reports_what_was_tuned() {
        let mut rx = converted();
        assert_eq!(rx.set_center(2000e6).unwrap(), 1675e6);
    }

    #[test]
    fn changing_the_lo_keeps_the_antenna_frequency() {
        let mut rx = converted();
        let set = rx
            .set_param("converter_lo", &ParamValue::Float(124_998_700.0))
            .unwrap();
        assert_eq!(set, ParamValue::Float(124_998_700.0));
        assert_eq!(rx.center(), 7.1e6);
        assert!(rx.params().iter().any(|(desc, value)| {
            desc.id == "converter_lo" && *value == ParamValue::Float(124_998_700.0)
        }));
    }

    #[test]
    fn a_bad_lo_value_is_refused() {
        let mut rx = converted();
        for bad in [
            ParamValue::Float(-1.0),
            ParamValue::Bool(true),
            ParamValue::Float(f64::NAN),
        ] {
            assert!(matches!(
                rx.set_param("converter_lo", &bad),
                Err(DeviceError::InvalidValue { .. })
            ));
        }
        assert_eq!(rx.center(), 7.1e6);
    }

    #[test]
    fn other_parameters_go_to_the_receiver() {
        assert_eq!(
            converted().set_param("nope", &ParamValue::Int(1)),
            Err(DeviceError::UnknownParam("nope".into()))
        );
    }

    #[test]
    fn arguments_are_split() {
        let args: DeviceArgs = "airspy,lo=125000000,center=7100000,serial=AB"
            .parse()
            .unwrap();
        let (inner, lo) = Converted::split_args(&args).unwrap();
        assert_eq!(lo, Some(125e6));
        assert_eq!(inner.driver, "airspy");
        assert_eq!(inner.get("lo"), None);
        assert_eq!(inner.get("center"), Some("132100000"));
        assert_eq!(inner.get("serial"), Some("AB"));

        let plain: DeviceArgs = "sim,center=7100000".parse().unwrap();
        assert_eq!(Converted::split_args(&plain).unwrap(), (plain, None));
    }

    #[test]
    fn a_bad_lo_is_refused() {
        for bad in ["sim,lo=abc", "sim,lo=-5", "sim,lo=0", "sim,lo=inf"] {
            let args: DeviceArgs = bad.parse().unwrap();
            assert!(
                matches!(
                    Converted::split_args(&args),
                    Err(DeviceError::InvalidArg { ref key, .. }) if key == "lo"
                ),
                "{bad}"
            );
        }
    }

    #[test]
    fn a_frequency_below_zero_is_not_tuned() {
        let mut rx = converted();
        assert_eq!(rx.set_center(-5e6).unwrap(), 0.0);
        assert_eq!(rx.center(), 0.0);
    }

    #[test]
    fn a_tuner_left_below_the_converter_is_brought_into_range() {
        // The tuner's lowest frequency is 101 MHz below what the antenna
        // can deliver through the converter.
        let rx = Converted::new(Box::new(Fake::at(24e6)), 125e6).unwrap();
        assert_eq!(rx.center(), 0.0);
    }

    #[test]
    fn without_a_centre_the_antenna_is_on_shortwave() {
        let args: DeviceArgs = "airspy,lo=125000000".parse().unwrap();
        let (inner, _) = Converted::split_args(&args).unwrap();
        assert_eq!(inner.get("center"), Some("132100000"));
    }

    #[test]
    fn an_lo_the_tuner_cannot_reach_past_is_refused() {
        assert!(matches!(
            Converted::new(Box::new(Fake::at(132.1e6)), 1.9e9),
            Err(DeviceError::InvalidArg { ref key, .. }) if key == "lo"
        ));
        let mut rx = converted();
        for bad in [1.9e9, 1.8e9, 0.0] {
            assert!(
                matches!(
                    rx.set_param("converter_lo", &ParamValue::Float(bad)),
                    Err(DeviceError::InvalidValue { .. })
                ),
                "{bad}"
            );
        }
        assert_eq!(rx.center(), 7.1e6);
        assert_eq!(rx.capabilities().freq_ranges, vec![(0.0, 1675e6)]);
    }
}
