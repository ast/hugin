use crate::{Scene, SimReceiver};
use hugin_device::{DeviceError, DeviceInfo, Driver, Receiver};
use hugin_types::DeviceArgs;

/// The `"sim"` driver. Arguments, all optional:
///
/// - `rate`: sample rate in Hz (default 768000)
/// - `center`: centre frequency in Hz (default 7.1 MHz)
/// - `realtime`: `true` to deliver at the sample rate (default), `false` to
///   deliver as fast as the engine accepts
/// - `samples`: stop after this many samples
/// - `seed`: seed of the noise generator
#[derive(Debug, Clone, Default)]
pub struct SimDriver;

impl SimDriver {
    pub const NAME: &'static str = "sim";
}

impl Driver for SimDriver {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn enumerate(&self) -> Result<Vec<DeviceInfo>, DeviceError> {
        Ok(vec![DeviceInfo {
            label: "Simulator (40 m test band)".into(),
            serial: None,
            args: DeviceArgs::new(Self::NAME),
        }])
    }

    fn open(&self, args: &DeviceArgs) -> Result<Box<dyn Receiver>, DeviceError> {
        Ok(Box::new(SimReceiver::from_args(
            Scene::forty_metres(),
            args,
        )?))
    }
}
