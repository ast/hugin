//! A simulated receiver: a band with a handful of known signals and a noise
//! floor, so that everything downstream can be developed and tested without
//! hardware.
//!
//! Signals sit at absolute radio frequencies, so retuning the simulated
//! receiver moves them across the passband as a real one would.

mod generator;
mod keying;
mod scene;
mod signal;
mod signal_kind;
mod sim_driver;
mod sim_receiver;

pub use generator::Generator;
pub use scene::Scene;
pub use signal::Signal;
pub use signal_kind::SignalKind;
pub use sim_driver::SimDriver;
pub use sim_receiver::SimReceiver;
