/// How much a value asks for attention. Colour is kept for the last two.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    /// As it usually is.
    Normal,
    /// Worth knowing: conditions are getting worse.
    Caution,
    /// Conditions are bad.
    Warning,
    /// Not known.
    Off,
}
