//! The analogue demodulators: AM, upper and lower sideband, and CW.

mod am;
mod cw;
mod setting;
mod shape;
mod ssb;
#[cfg(test)]
mod testutil;

pub use am::Am;
pub use cw::Cw;
pub use ssb::Ssb;

use hugin_plugin_api::Registry;

/// Stop-band attenuation of the channel filters: as much as the decimation
/// before them leaves of what lies outside the channel.
const FILTER_ATTENUATION_DB: f64 = 80.0;

/// Time over which a channel filter moves to a new setting, in seconds.
/// Long enough not to click, short enough to follow a dragged control.
const FILTER_FADE_S: f64 = 0.010;

/// Adds this crate's demodulators to a registry.
pub fn register(registry: &mut Registry) {
    registry.register_demod(Am::INFO, || Box::new(Am::new()));
    registry.register_demod(Ssb::USB, || Box::new(Ssb::upper()));
    registry.register_demod(Ssb::LSB, || Box::new(Ssb::lower()));
    registry.register_demod(Cw::INFO, || Box::new(Cw::new()));
}

/// The mean power of samples, where a carrier at full scale is 1; `None`
/// of no samples.
pub(crate) fn mean_power(samples: &[num_complex::Complex32]) -> Option<f32> {
    if samples.is_empty() {
        return None;
    }
    let sum: f32 = samples.iter().map(|sample| sample.norm_sqr()).sum();
    Some(sum / samples.len() as f32)
}
