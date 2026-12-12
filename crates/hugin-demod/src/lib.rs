//! The analogue demodulators: AM, upper and lower sideband, and CW.

mod am;
mod cw;
mod setting;
mod ssb;
#[cfg(test)]
mod testutil;

pub use am::Am;
pub use cw::Cw;
pub use ssb::Ssb;

use hugin_plugin_api::Registry;

/// Stop-band attenuation of the channel filters.
const FILTER_ATTENUATION_DB: f64 = 60.0;

/// Adds this crate's demodulators to a registry.
pub fn register(registry: &mut Registry) {
    registry.register_demod(Am::INFO, || Box::new(Am::new()));
    registry.register_demod(Ssb::USB, || Box::new(Ssb::upper()));
    registry.register_demod(Ssb::LSB, || Box::new(Ssb::lower()));
    registry.register_demod(Cw::INFO, || Box::new(Cw::new()));
}
