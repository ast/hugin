use serde::{Deserialize, Serialize};

/// What a parameter means beyond its own owner, so that a client can offer
/// a control that fits: for example, let the edges of a channel's passband
/// be dragged on the spectrum display, without knowing the demodulator.
///
/// Frequencies are in Hz and distances are never negative.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ParamRole {
    /// Distance from the channel frequency to the nearer edge of the
    /// passband.
    PassbandInner,
    /// Distance from the channel frequency to the farther edge of the
    /// passband.
    PassbandOuter,
    /// Width of a passband centred on the channel frequency.
    PassbandWidth,
}
