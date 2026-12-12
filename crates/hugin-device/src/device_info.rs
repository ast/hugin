use hugin_types::DeviceArgs;

/// One device found by `Driver::enumerate`.
#[derive(Debug, Clone, PartialEq)]
pub struct DeviceInfo {
    /// Human-readable name, e.g. `"Airspy HF+ Discovery"`.
    pub label: String,
    pub serial: Option<String>,
    /// Passing these to `Driver::open` opens this device.
    pub args: DeviceArgs,
}
