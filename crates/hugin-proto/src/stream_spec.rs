use crate::{AudioCodec, SpectrumSource, Traces};
use hugin_types::ChannelId;
use serde::{Deserialize, Serialize};

/// What a client wants delivered on one subscription.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum StreamSpec {
    /// Spectrum rows reduced to the client's viewport: the frequency range
    /// `f_lo..f_hi` (absolute Hz) in `bins` columns, at most `max_fps` rows
    /// per second.
    Spectrum {
        source: SpectrumSource,
        f_lo: f64,
        f_hi: f64,
        bins: u16,
        max_fps: u8,
        traces: Traces,
    },
    /// Demodulated audio of one channel.
    Audio {
        channel: ChannelId,
        codec: AudioCodec,
    },
    /// The signals found in the wideband spectrum: what stands at least
    /// `threshold_db` over the noise floor, told every `every_ms` of
    /// signal in a `ServerMsg::Signals`.
    Signals { threshold_db: f32, every_ms: u32 },
}
