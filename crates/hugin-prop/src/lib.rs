//! Shortwave conditions at the receiver: where the sun is, what the sun
//! has been doing, and from the two a rough guess at which bands carry.
//!
//! All of it is arithmetic on what it is given: the place, the time and
//! the space weather. Nothing here measures anything, and the band
//! ratings in particular are an estimate, no more.

mod estimate;
mod rated_band;
mod rating;
mod report;
mod space_weather;
mod sun;

pub use estimate::Estimate;
pub use rated_band::RatedBand;
pub use rating::Rating;
pub use report::Report;
pub use space_weather::SpaceWeather;
pub use sun::{Daylight, Sun};
