use crate::AirspyReceiver;
use crate::ffi;
use hugin_device::{DeviceError, DeviceInfo, Driver, Receiver};
use hugin_types::DeviceArgs;

/// The `"airspy"` driver, for the Airspy R2 and Mini. Arguments, all
/// optional:
///
/// - `serial`: serial number in hexadecimal, to pick one of several devices
/// - `rate`: sample rate in Hz (default 2500000, or the lowest the device
///   has if it lacks that)
/// - `center`: centre frequency in Hz (default 132.1 MHz, which is 7.1 MHz
///   behind a converter with a 125 MHz oscillator)
#[derive(Debug, Clone, Default)]
pub struct AirspyDriver;

impl AirspyDriver {
    pub const NAME: &'static str = "airspy";

    /// Serial numbers of the connected devices.
    fn serials() -> Vec<u64> {
        // SAFETY: a null buffer with a count of zero only asks for the
        // number of devices.
        let count = unsafe { ffi::airspy_list_devices(std::ptr::null_mut(), 0) };
        if count <= 0 {
            return Vec::new();
        }
        let mut serials = vec![0u64; count as usize];
        // SAFETY: the buffer holds `count` serial numbers.
        let found = unsafe { ffi::airspy_list_devices(serials.as_mut_ptr(), count) };
        serials.truncate(found.max(0) as usize);
        serials
    }
}

impl Driver for AirspyDriver {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn enumerate(&self) -> Result<Vec<DeviceInfo>, DeviceError> {
        Ok(Self::serials()
            .into_iter()
            .map(|serial| {
                let serial = format!("{serial:016X}");
                DeviceInfo {
                    label: "Airspy".into(),
                    args: DeviceArgs::new(Self::NAME).with("serial", serial.clone()),
                    serial: Some(serial),
                }
            })
            .collect())
    }

    fn open(&self, args: &DeviceArgs) -> Result<Box<dyn Receiver>, DeviceError> {
        Ok(Box::new(AirspyReceiver::open(args)?))
    }
}
