use crate::DeviceError;
use hugin_types::DeviceArgs;
use std::str::FromStr;

/// The arguments the hardware backends take alike: which device to open,
/// and how it starts.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct OpenArgs {
    /// The serial number of the device, given in hexadecimal.
    pub serial: Option<u64>,
    /// Sample rate in Hz.
    pub rate: Option<f64>,
    /// Centre frequency in Hz.
    pub center: Option<f64>,
}

impl OpenArgs {
    /// Reads `serial`, `rate` and `center`. Any other argument is refused.
    pub fn parse(args: &DeviceArgs) -> Result<OpenArgs, DeviceError> {
        let mut open = OpenArgs::default();
        for (key, value) in &args.args {
            match key.as_str() {
                "serial" => {
                    open.serial = Some(u64::from_str_radix(value, 16).map_err(|_| {
                        DeviceError::InvalidArg {
                            key: key.clone(),
                            reason: format!("'{value}' is not a hexadecimal serial number"),
                        }
                    })?)
                }
                "rate" => open.rate = Some(parse_arg(key, value)?),
                "center" => open.center = Some(parse_arg(key, value)?),
                _ => {
                    return Err(DeviceError::InvalidArg {
                        key: key.clone(),
                        reason: "unknown argument".into(),
                    });
                }
            }
        }
        Ok(open)
    }
}

/// The value of a device argument, read as what it is to be.
pub fn parse_arg<T: FromStr>(key: &str, value: &str) -> Result<T, DeviceError> {
    value.parse().map_err(|_| DeviceError::InvalidArg {
        key: key.to_string(),
        reason: format!("cannot parse '{value}'"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shared_arguments_are_read_and_others_refused() {
        let args: DeviceArgs = "airspy,serial=A1b2,rate=2500000,center=7.1e6"
            .parse()
            .unwrap();
        assert_eq!(
            OpenArgs::parse(&args),
            Ok(OpenArgs {
                serial: Some(0xa1b2),
                rate: Some(2_500_000.0),
                center: Some(7_100_000.0),
            })
        );
        assert_eq!(
            OpenArgs::parse(&DeviceArgs::new("airspy")),
            Ok(OpenArgs::default())
        );
        for bad in ["x,serial=not-hex", "x,rate=abc", "x,center=x", "x,gain=3"] {
            assert!(
                matches!(
                    OpenArgs::parse(&bad.parse().unwrap()),
                    Err(DeviceError::InvalidArg { .. })
                ),
                "{bad}"
            );
        }
    }
}
