use hugin_types::ChannelId;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SpectrumSource {
    /// The full device bandwidth.
    Wideband,
    /// The down-converted IQ of one channel, for fine frequency resolution.
    Channel(ChannelId),
}
