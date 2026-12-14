use super::level::Level;

/// One instrument: a value, and under it what goes with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tile {
    pub value: String,
    pub detail: String,
    pub level: Level,
}

impl Tile {
    pub fn new(value: impl Into<String>, detail: impl Into<String>, level: Level) -> Tile {
        Tile {
            value: value.into(),
            detail: detail.into(),
            level,
        }
    }

    /// What is not known.
    pub fn off() -> Tile {
        Tile::new("–", "", Level::Off)
    }
}
