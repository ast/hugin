use hugin_types::FilterPreset;
use serde::{Deserialize, Serialize};

/// A demodulator the engine offers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DemodDesc {
    /// What `ChannelConfig::demod` and `Command::SetChannelDemod` take.
    pub id: String,
    /// Short name for menus, e.g. `"USB"`.
    pub name: String,
    /// Filter settings the demodulator suggests, narrowest first.
    pub presets: Vec<FilterPreset>,
}
