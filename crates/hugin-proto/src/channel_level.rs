use hugin_types::ChannelId;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ChannelLevel {
    pub channel: ChannelId,
    /// Power inside the channel passband.
    pub level_dbfs: f32,
}
