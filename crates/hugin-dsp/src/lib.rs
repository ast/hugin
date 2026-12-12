pub mod biquad;
pub mod ddc;
pub mod deemphasis;
pub mod design;
pub mod fir;
pub mod fm_demod;
pub mod halfband;
pub mod mixer;
pub mod noise_squelch;
pub mod resampler;
pub mod ringbuffer;
pub mod rotate;
pub mod spectrum;
pub mod stage;
#[cfg(test)]
mod testutil;
pub mod traits;

pub use biquad::{Biquad, Q_BUTTERWORTH};
pub use ddc::{Ddc, DdcError, DdcPlan};
pub use deemphasis::Deemphasis;
pub use fm_demod::FmDemod;
pub use halfband::HalfbandDecimator;
pub use mixer::Mixer;
pub use noise_squelch::NoiseSquelch;
pub use resampler::Resampler;
pub use stage::Stage;

// Trait re-exports
pub use traits::{Decimator, DelayLine, Filter};

// FIR re-exports
pub use fir::chain::{ChainDecimator, ChainableDecimator};
pub use fir::constant::FirFilter;
pub use fir::decimator::FirDecimator;
pub use fir::dot_product;
pub use fir::dynamic::DynFirFilter;
pub use fir::dynamic_cplx::DynFirComplex;
pub use fir::kernels;
pub use fir::naive::NaiveFirFilter;
