use hugin_prop::Rating;

/// A band and how it is likely to carry.
#[derive(Debug, Clone, PartialEq)]
pub struct Chip {
    /// The band as it is read at a glance: "40" for the 40 m band.
    pub label: String,
    /// Its name in full, with the rating in words.
    pub about: String,
    pub rating: Rating,
    /// Its edges, in Hz: where a click on it leads.
    pub lo_hz: f64,
    pub hi_hz: f64,
}
