use crate::running_stream::RunningStream;
use hugin_device::Receiver;
use hugin_proto::{DeviceState, StreamStatus};

/// The receiver the engine currently has open.
pub(crate) struct OpenDevice {
    pub(crate) driver: String,
    pub(crate) label: String,
    pub(crate) serial: Option<String>,
    pub(crate) receiver: Box<dyn Receiver>,
    /// Whether the receiver has been asked to stream. It does while
    /// somebody takes what comes of it, and rests when nobody does.
    pub(crate) wanted: bool,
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
            stream: match (&self.stream, self.wanted) {
                (Some(_), _) => StreamStatus::Streaming,
                (None, true) => StreamStatus::Standby,
                (None, false) => StreamStatus::Stopped,
            },
            freq_ranges: capabilities.freq_ranges,
            sample_rates: capabilities.sample_rates,
            params: self.receiver.params(),
        }
    }
}
