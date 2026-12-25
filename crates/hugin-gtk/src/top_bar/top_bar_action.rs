/// Something the user did in the top bar.
#[derive(Debug, Clone, PartialEq)]
pub enum TopBarAction {
    /// Tune the channel to this frequency in Hz.
    Tune(f64),
    /// Centre the receiver on this frequency in Hz.
    Center(f64),
    /// The volume control's position, from 0 to 1.
    Volume(f64),
    /// Silence the sound, or let it be heard again.
    Mute(bool),
    /// Show or hide the settings panel.
    PanelRevealed(bool),
}
