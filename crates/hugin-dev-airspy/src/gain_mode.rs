/// How the three gain stages of an Airspy are set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GainMode {
    /// One setting, the stages balanced by the library to stand strong
    /// signals: the choice behind an up-converter on shortwave.
    #[default]
    Linearity,
    /// One setting, balanced for the lowest noise.
    Sensitivity,
    /// Each stage by itself.
    Manual,
}

impl GainMode {
    pub const ALL: [GainMode; 3] = [GainMode::Linearity, GainMode::Sensitivity, GainMode::Manual];

    pub fn id(self) -> &'static str {
        match self {
            GainMode::Linearity => "linearity",
            GainMode::Sensitivity => "sensitivity",
            GainMode::Manual => "manual",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            GainMode::Linearity => "Linearity",
            GainMode::Sensitivity => "Sensitivity",
            GainMode::Manual => "Manual",
        }
    }

    pub fn from_id(id: &str) -> Option<GainMode> {
        GainMode::ALL.into_iter().find(|mode| mode.id() == id)
    }
}
