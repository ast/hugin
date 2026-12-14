/// How a frequency is likely to carry over long distances, as estimated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rating {
    /// Above what the ionosphere returns, or absorbed on the way.
    Closed,
    /// Near one of the limits: openings, weak or short.
    Fair,
    /// Well between the limits.
    Good,
}

impl Rating {
    pub fn name(self) -> &'static str {
        match self {
            Rating::Closed => "closed",
            Rating::Fair => "fair",
            Rating::Good => "good",
        }
    }
}
