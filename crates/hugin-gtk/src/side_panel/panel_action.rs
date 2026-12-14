use crate::display_settings::DisplaySettings;
use hugin_proto::WindowKind;
use hugin_types::ParamValue;
use std::rc::Rc;

/// Something the user did in the settings panel.
#[derive(Debug, Clone, PartialEq)]
pub enum PanelAction {
    ChannelParam(String, ParamValue),
    /// Use the filter preset with this index among those shown.
    Preset(usize),
    DeviceParam(String, ParamValue),
    /// Start or stop streaming.
    Run(bool),
    SampleRate(f64),
    FftSize(u32),
    Window(WindowKind),
    RowsPerSecond(f32),
    /// New scales, layout or trace decay.
    Display(DisplaySettings),
    /// Fit the scales to what is being received now.
    FitLevels,
    /// Back to the layout the program starts with, with fitted scales.
    ResetDisplay,
    /// A known frequency was chosen from the list: tune to it, in its
    /// mode if it names one.
    Station {
        freq_hz: f64,
        mode: Option<String>,
    },
    /// Bookmark the channel's frequency.
    Bookmark,
    /// Show or hide the strip of bands on the display.
    Bands(bool),
    /// Show or hide the names of known frequencies on the display.
    Labels(bool),
    /// A signal that was found was chosen from the list: tune to where
    /// it is strongest, in Hz.
    Signal(f64),
    /// Look for signals, or stop.
    FindSignals(bool),
    /// Say what the signal the channel is on may be.
    Identify,
    /// A band was chosen: go to it. Its edges, in Hz.
    Band {
        lo_hz: f64,
        hi_hz: f64,
    },
}

/// Who a part of the panel tells what the user did.
pub type ActionHandler = Rc<dyn Fn(PanelAction)>;
