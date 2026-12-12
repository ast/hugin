use crate::AirspyHfReceiver;
use crate::ffi;
use hugin_device::{DeviceError, DeviceInfo, Driver, Receiver};
use hugin_types::DeviceArgs;

/// The `"airspyhf"` driver. Arguments, all optional:
///
/// - `serial`: serial number in hexadecimal, to pick one of several devices
/// - `rate`: sample rate in Hz (default 768000)
/// - `center`: centre frequency in Hz (default 7.1 MHz)
#[derive(Debug, Clone, Default)]
pub struct AirspyHfDriver;

impl AirspyHfDriver {
    pub const NAME: &'static str = "airspyhf";

    /// Serial numbers of the connected devices.
    fn serials() -> Vec<u64> {
        // SAFETY: a null buffer with a count of zero only asks for the
        // number of devices.
        let count = unsafe { ffi::airspyhf_list_devices(std::ptr::null_mut(), 0) };
        if count <= 0 {
            return Vec::new();
        }
        let mut serials = vec![0u64; count as usize];
        // SAFETY: the buffer holds `count` serial numbers.
        let found = unsafe { ffi::airspyhf_list_devices(serials.as_mut_ptr(), count) };
        serials.truncate(found.max(0) as usize);
        serials
    }
}

impl Driver for AirspyHfDriver {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn enumerate(&self) -> Result<Vec<DeviceInfo>, DeviceError> {
        Ok(Self::serials()
            .into_iter()
            .map(|serial| {
                let serial = format!("{serial:016X}");
                DeviceInfo {
                    label: "Airspy HF+".into(),
                    args: DeviceArgs::new(Self::NAME).with("serial", serial.clone()),
                    serial: Some(serial),
                }
            })
            .collect())
    }

    fn open(&self, args: &DeviceArgs) -> Result<Box<dyn Receiver>, DeviceError> {
        Ok(Box::new(AirspyHfReceiver::open(args)?))
    }
}
