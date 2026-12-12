// The constants are pasted from the design tool at full precision.
#![allow(clippy::excessive_precision)]

// Filters are designed with this tool
// https://pypi.org/project/pyfda/

pub mod fm_200_384;
pub mod fm_200_768;
pub mod hb_35;

pub use fm_200_384::FM_32;
pub use fm_200_768::FM_64;

pub use hb_35::HB_35;
