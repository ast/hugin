use crate::SignalKind;

#[derive(Debug, Clone, PartialEq)]
pub struct Signal {
    /// Absolute frequency in Hz: the carrier, or the suppressed carrier for
    /// sideband signals.
    pub freq_hz: f64,
    /// Peak envelope level relative to full scale.
    pub level_dbfs: f64,
    pub kind: SignalKind,
}
