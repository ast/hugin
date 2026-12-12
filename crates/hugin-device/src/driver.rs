use crate::{DeviceError, DeviceInfo, Receiver};
use hugin_types::DeviceArgs;

/// A receiver backend: finds and opens devices of one kind.
pub trait Driver: Send + Sync {
    /// Short identifier used in `DeviceArgs::driver`, e.g. `"airspyhf"`.
    fn name(&self) -> &'static str;

    /// Devices currently available.
    fn enumerate(&self) -> Result<Vec<DeviceInfo>, DeviceError>;

    fn open(&self, args: &DeviceArgs) -> Result<Box<dyn Receiver>, DeviceError>;
}
