use crate::WindowKind;
use serde::{Deserialize, Serialize};

/// Settings of the wideband spectrum analyser, shared by all clients.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SpectrumConfig {
    /// A power of two, `MIN_FFT_SIZE..=MAX_FFT_SIZE`.
    pub fft_size: u32,
    pub window: WindowKind,
    /// Full-resolution rows produced per second.
    pub rows_per_s: f32,
}

impl SpectrumConfig {
    pub const MIN_FFT_SIZE: u32 = 256;
    /// 2.9 Hz per bin at 768 kS/s, a third of a second of signal per row.
    pub const DEFAULT_FFT_SIZE: u32 = 1 << 18;
    pub const MAX_FFT_SIZE: u32 = 1 << 22;
    pub const MAX_ROWS_PER_S: f32 = 200.0;

    pub fn validate(&self) -> Result<(), String> {
        if !self.fft_size.is_power_of_two()
            || !(Self::MIN_FFT_SIZE..=Self::MAX_FFT_SIZE).contains(&self.fft_size)
        {
            return Err(format!(
                "fft_size {} must be a power of two between {} and {}",
                self.fft_size,
                Self::MIN_FFT_SIZE,
                Self::MAX_FFT_SIZE
            ));
        }
        if !(self.rows_per_s > 0.0 && self.rows_per_s <= Self::MAX_ROWS_PER_S) {
            return Err(format!(
                "rows_per_s {} must be above 0 and at most {}",
                self.rows_per_s,
                Self::MAX_ROWS_PER_S
            ));
        }
        Ok(())
    }
}

impl Default for SpectrumConfig {
    fn default() -> Self {
        SpectrumConfig {
            fft_size: Self::DEFAULT_FFT_SIZE,
            window: WindowKind::Hann,
            rows_per_s: 20.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate() {
        assert!(SpectrumConfig::default().validate().is_ok());
        assert!(
            SpectrumConfig {
                fft_size: 1000,
                ..Default::default()
            }
            .validate()
            .is_err()
        );
        assert!(
            SpectrumConfig {
                fft_size: 128,
                ..Default::default()
            }
            .validate()
            .is_err()
        );
        assert!(
            SpectrumConfig {
                rows_per_s: 0.0,
                ..Default::default()
            }
            .validate()
            .is_err()
        );
        assert!(
            SpectrumConfig {
                rows_per_s: f32::NAN,
                ..Default::default()
            }
            .validate()
            .is_err()
        );
    }
}
