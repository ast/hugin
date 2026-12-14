use serde::{Deserialize, Serialize};

/// What the engine actually delivers for an accepted subscription.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SubInfo {
    Spectrum { f_lo: f64, f_hi: f64, bins: u16 },
    Audio { sample_rate: u32, channels: u8 },
    Signals { every_ms: u32 },
}
