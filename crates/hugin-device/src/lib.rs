//! The interface between the engine and receiver backends.
//!
//! A backend crate implements `Driver` (discovery and opening) and `Receiver`
//! (one open device). While streaming, the receiver hands samples to the
//! `IqSink` it was started with. The sink owns sample counting, timestamps
//! and distribution; backends only deliver samples and report losses.

mod capabilities;
mod converted;
mod device_error;
mod device_info;
mod driver;
mod iq_sink;
mod open_args;
mod receiver;
mod source_event;

pub use capabilities::{Capabilities, nearest_in};
pub use converted::Converted;
pub use device_error::DeviceError;
pub use device_info::DeviceInfo;
pub use driver::Driver;
pub use iq_sink::{IqBlockMut, IqSink};
pub use open_args::{OpenArgs, parse_arg};
pub use receiver::Receiver;
pub use source_event::SourceEvent;
