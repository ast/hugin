//! What a plugin crate implements to add signal processing to the engine.
//!
//! The interface is deliberately narrow: slices of samples in, samples or
//! serialisable events out, settings described as data. Plugins are compiled
//! in today; nothing here would stop them from living behind another
//! boundary later.

mod demod_entry;
mod demod_info;
mod demodulator;
mod plugin_error;
mod registry;

pub use demod_entry::DemodEntry;
pub use demod_info::DemodInfo;
pub use demodulator::Demodulator;
pub use plugin_error::PluginError;
pub use registry::Registry;
