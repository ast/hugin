use crate::Rating;
use hugin_bandplan::Kind;

/// A band of the band plan with how it is likely to carry.
#[derive(Debug, Clone, PartialEq)]
pub struct RatedBand {
    pub name: String,
    pub kind: Kind,
    /// Its edges, in Hz.
    pub lo_hz: f64,
    pub hi_hz: f64,
    pub rating: Rating,
}
