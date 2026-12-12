/// A block-processing DSP stage.
///
/// A stage consumes all of `input` on every call, keeping whatever history it
/// needs internally, and appends its output to `out`. The caller clears and
/// reuses `out`, so the steady state allocates nothing. Splitting the same
/// input into different block sizes must not change the output.
pub trait Stage<I, O>: Send {
    fn process(&mut self, input: &[I], out: &mut Vec<O>);

    /// Forgets all history, as after a gap in the input.
    fn reset(&mut self);

    /// Group delay in input samples, for timestamping the output.
    fn delay(&self) -> f64 {
        0.0
    }
}
