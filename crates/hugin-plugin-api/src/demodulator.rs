use crate::PluginError;
use hugin_types::{FilterPreset, ParamDesc, ParamValue};
use num_complex::Complex32;

/// Turns the IQ of one channel into audio. Runs in the real-time audio path
/// of a channel thread, so `process` must not block or allocate in the
/// steady state.
pub trait Demodulator: Send {
    /// Sample rate of the audio produced, in Hz. Must divide 48000.
    fn audio_rate(&self) -> u32;

    /// The demodulator's settings and their current values.
    fn params(&self) -> Vec<(ParamDesc, ParamValue)>;

    /// Filter settings worth offering by name, narrowest first. The same
    /// for every instance.
    fn presets(&self) -> Vec<FilterPreset> {
        Vec::new()
    }

    /// Returns the value actually set, which may be the nearest allowed one.
    ///
    /// This is called on a demodulator that is running, between calls of
    /// `process`, and what is heard must not click: the history is kept and
    /// the change is made gradually where an abrupt one would be heard.
    fn set_param(&mut self, id: &str, value: &ParamValue) -> Result<ParamValue, PluginError>;

    /// The band the demodulator listens to, in Hz relative to the channel
    /// frequency. Shown on the spectrum display.
    fn passband(&self) -> (f32, f32);

    /// Consumes all of `iq`, which is centred on the channel frequency at
    /// the rate named in the demodulator's `DemodInfo`, and appends audio.
    fn process(&mut self, iq: &[Complex32], audio: &mut Vec<f32>);

    /// The mean power of what the channel filter let through in the last
    /// call of `process`, where a carrier at full scale is 1: the level of
    /// the signal listened to, before any gain control. `None` if the
    /// demodulator does not measure it, or has processed nothing yet.
    fn level(&self) -> Option<f32> {
        None
    }

    /// Forgets all history, as after a gap in the input.
    fn reset(&mut self);

    /// A copy with the same settings and no history.
    fn clone_box(&self) -> Box<dyn Demodulator>;
}
