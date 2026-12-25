//! Receiver backend for the Airspy R2 and Mini, through libairspy.

mod airspy_driver;
mod airspy_receiver;
mod ffi;
mod gain;
mod gain_mode;

pub use airspy_driver::AirspyDriver;
pub use airspy_receiver::AirspyReceiver;
pub use gain::{Gain, GainCall};
pub use gain_mode::GainMode;
