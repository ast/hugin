use crate::{DemodInfo, Demodulator};

/// A registered demodulator: what it is and how to make one.
#[derive(Clone, Copy)]
pub struct DemodEntry {
    pub info: DemodInfo,
    pub create: fn() -> Box<dyn Demodulator>,
}
