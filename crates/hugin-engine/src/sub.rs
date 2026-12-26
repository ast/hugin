use crate::audio_sub::AudioSub;
use crate::spectrum_sub::SpectrumSub;

/// One subscription of a client.
pub(crate) enum Sub {
    /// Fed by the connection's loop, row by row.
    Spectrum(Box<SpectrumSub>),
    /// Runs by itself; kept here so that it ends with the subscription.
    Audio { _task: AudioSub },
}
