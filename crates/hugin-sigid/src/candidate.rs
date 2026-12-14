use crate::KnownSignal;

/// A kind of signal that what was found may be.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate<'a> {
    pub signal: &'a KnownSignal,
    /// How well it fits, from 0 to 1. For ranking, not a probability.
    pub score: f32,
    /// Why it is a candidate, in words.
    pub why: String,
}
