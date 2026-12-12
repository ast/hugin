/// What the engine needs to know about a demodulator before creating one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DemodInfo {
    /// Stable identifier, e.g. `"hugin.demod.usb"`.
    pub id: &'static str,
    /// Short name for menus, e.g. `"USB"`.
    pub name: &'static str,
    /// Sample rate of the channel IQ the demodulator wants, in Hz.
    pub channel_rate: u32,
}
