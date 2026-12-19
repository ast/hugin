use super::edge::Edge;
use crate::display_settings::DisplaySettings;

/// Something the user did on the spectrum display, or something it needs.
#[derive(Debug, Clone, PartialEq)]
pub enum ViewAction {
    /// Tune the channel to this frequency in Hz.
    Tune(f64),
    /// A labelled frequency was clicked: tune to it, in its mode if it
    /// names one.
    Station { freq_hz: f64, mode: Option<String> },
    /// The band at this frequency in Hz was asked for as a whole.
    Band(f64),
    /// Tune the channel by `steps` steps of `step_hz`.
    TuneSteps { steps: i32, step_hz: f64 },
    /// Move an edge of the selected channel's passband to this frequency
    /// in Hz.
    PassbandEdge { edge: Edge, freq_hz: f64 },
    /// The secondary button was pressed at this place in the widget, over
    /// this frequency in Hz: a menu is wanted.
    Menu { x: f64, y: f64, freq_hz: f64 },
    /// The frequencies or the number of pixels shown changed: the spectrum
    /// asked of the engine should follow.
    ViewChanged,
    /// The user changed a scale or the layout on the display itself.
    Display(DisplaySettings),
    /// The display cannot work; the text says why.
    Fault(String),
}
