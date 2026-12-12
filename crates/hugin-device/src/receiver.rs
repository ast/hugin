use crate::{Capabilities, DeviceError, IqSink};
use hugin_types::{ParamDesc, ParamValue};

/// One open receiver.
///
/// All methods are called from the engine's controller thread and may block
/// for as long as a device control transfer takes.
pub trait Receiver: Send {
    fn capabilities(&self) -> Capabilities;

    fn sample_rate(&self) -> f64;

    /// Only while stopped. Returns the rate actually set.
    fn set_sample_rate(&mut self, hz: f64) -> Result<f64, DeviceError>;

    fn center(&self) -> f64;

    /// Allowed while streaming. Returns the frequency actually tuned.
    fn set_center(&mut self, hz: f64) -> Result<f64, DeviceError>;

    /// Device settings beyond rate and frequency: gain stages, AGC,
    /// attenuator, preamplifier and so on, with their current values.
    fn params(&self) -> Vec<(ParamDesc, ParamValue)>;

    /// Returns the value actually set.
    fn set_param(&mut self, id: &str, value: &ParamValue) -> Result<ParamValue, DeviceError>;

    /// Starts delivering samples to `sink` from a thread of the backend's
    /// own. Returns once streaming has started.
    fn start(&mut self, sink: Box<dyn IqSink>) -> Result<(), DeviceError>;

    /// Stops streaming and drops the sink. After this returns, the sink is
    /// no longer called.
    fn stop(&mut self) -> Result<(), DeviceError>;

    fn is_streaming(&self) -> bool;
}
