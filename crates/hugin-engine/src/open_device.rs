use crate::running_stream::RunningStream;
use hugin_device::Receiver;
use hugin_proto::DeviceState;

/// The receiver the engine currently has open.
pub(crate) struct OpenDevice {
    pub(crate) driver: String,
    pub(crate) label: String,
    pub(crate) serial: Option<String>,
    pub(crate) receiver: Box<dyn Receiver>,
    pub(crate) stream: Option<RunningStream>,
}

impl OpenDevice {
    /// The device as clients see it.
    pub(crate) fn state(&self) -> DeviceState {
        let capabilities = self.receiver.capabilities();
        DeviceState {
            driver: self.driver.clone(),
            label: self.label.clone(),
            serial: self.serial.clone(),
            center_hz: self.receiver.center(),
            sample_rate: self.receiver.sample_rate(),
            streaming: self.stream.is_some(),
            freq_ranges: capabilities.freq_ranges,
            sample_rates: capabilities.sample_rates,
            params: self.receiver.params(),
        }
    }
}
