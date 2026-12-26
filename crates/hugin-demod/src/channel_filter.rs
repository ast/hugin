use crate::shape::Shape;
use hugin_dsp::design::kaiser::kaiser_bandpass;
use hugin_dsp::{ComplexFir, Stage};
use hugin_plugin_api::PluginError;
use hugin_types::{ParamDesc, ParamValue};
use num_complex::Complex32;

/// Stop-band attenuation: as much as the decimation before the filter
/// leaves of what lies outside the channel.
const ATTENUATION_DB: f64 = 80.0;

/// Time over which the filter moves to a new setting, in seconds. Long
/// enough not to click, short enough to follow a dragged control.
const FADE_S: f64 = 0.010;

/// The filter a demodulator picks its signal out with: what lies between
/// two edges, falling as steeply at them as its shape says.
///
/// Its length, and with it its delay, depends on the shape alone, so a
/// change of width does not move the audio in time. A change of either
/// is crossfaded and keeps the filter's history.
#[derive(Debug, Clone)]
pub(crate) struct ChannelFilter {
    rate: f64,
    /// Width of the edges for a sharp, normal and soft shape, in Hz.
    transitions_hz: [f64; 3],
    edges_hz: (f64, f64),
    shape: Shape,
    fir: ComplexFir,
    /// What the last block left of the signal.
    filtered: Vec<Complex32>,
}

impl ChannelFilter {
    /// A filter at `rate` samples per second that passes what lies
    /// between `edges_hz`, of the default shape.
    pub(crate) fn new(rate: u32, transitions_hz: [f64; 3], edges_hz: (f64, f64)) -> ChannelFilter {
        let rate = rate as f64;
        let shape = Shape::default();
        ChannelFilter {
            rate,
            transitions_hz,
            edges_hz,
            shape,
            fir: ComplexFir::new(taps(rate, edges_hz, shape.pick(transitions_hz))),
            filtered: Vec::new(),
        }
    }

    pub(crate) fn edges_hz(&self) -> (f64, f64) {
        self.edges_hz
    }

    pub(crate) fn set_edges_hz(&mut self, edges_hz: (f64, f64)) {
        self.edges_hz = edges_hz;
        self.retune();
    }

    /// The shape as a setting, for the demodulator's list of them.
    pub(crate) fn describe_shape(&self) -> (ParamDesc, ParamValue) {
        self.shape.describe()
    }

    /// Takes a new value for the shape and returns it as it was taken.
    pub(crate) fn set_shape(&mut self, value: &ParamValue) -> Result<ParamValue, PluginError> {
        self.shape = Shape::accept(value)?;
        self.retune();
        Ok(self.shape.param_value())
    }

    fn retune(&mut self) {
        let transition = self.shape.pick(self.transitions_hz);
        self.fir.set_taps(
            taps(self.rate, self.edges_hz, transition),
            (self.rate * FADE_S) as usize,
        );
    }

    /// Filters a block and returns what is left of it.
    pub(crate) fn process(&mut self, iq: &[Complex32]) -> &[Complex32] {
        self.filtered.clear();
        self.fir.process(iq, &mut self.filtered);
        &self.filtered
    }

    /// The mean power of the last block after the filter, where a
    /// carrier at full scale is 1; `None` before any block.
    pub(crate) fn level(&self) -> Option<f32> {
        if self.filtered.is_empty() {
            return None;
        }
        let sum: f32 = self.filtered.iter().map(|sample| sample.norm_sqr()).sum();
        Some(sum / self.filtered.len() as f32)
    }

    pub(crate) fn reset(&mut self) {
        self.filtered.clear();
        self.fir.reset();
    }
}

fn taps(rate: f64, (lo, hi): (f64, f64), transition_hz: f64) -> Vec<Complex32> {
    kaiser_bandpass(rate, lo, hi, transition_hz, ATTENUATION_DB)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TRANSITIONS_HZ: [f64; 3] = [100.0, 200.0, 400.0];

    #[test]
    fn the_length_follows_the_shape_and_not_the_width() {
        let [sharp, normal, soft] = TRANSITIONS_HZ;
        let len = |edges, transition| taps(12_000.0, edges, transition).len();
        assert_eq!(len((150.0, 2850.0), normal), len((300.0, 2100.0), normal));
        assert_eq!(len((150.0, 2850.0), normal), len((-50.0, 50.0), normal));
        assert!(len((150.0, 2850.0), sharp) > len((150.0, 2850.0), normal));
        assert!(len((150.0, 2850.0), soft) < len((150.0, 2850.0), normal));
    }

    #[test]
    fn a_shape_that_is_none_is_refused_and_changes_nothing() {
        let mut filter = ChannelFilter::new(12_000, TRANSITIONS_HZ, (150.0, 2850.0));
        let before = filter.describe_shape();
        assert!(filter.set_shape(&ParamValue::Str("round".into())).is_err());
        assert_eq!(filter.describe_shape(), before);
    }

    #[test]
    fn the_level_is_that_of_what_passes() {
        let mut filter = ChannelFilter::new(12_000, TRANSITIONS_HZ, (150.0, 2850.0));
        assert_eq!(filter.level(), None);
        // A carrier of half scale in the passband, one beside it outside.
        let signal = hugin_testsig::tones(&[(1000.0, 0.5), (-1000.0, 0.5)], 12_000.0, 6000);
        filter.process(&signal[..3000]);
        filter.process(&signal[3000..]);
        let level = filter.level().unwrap();
        assert!((level - 0.25).abs() < 0.01, "{level}");
    }
}
