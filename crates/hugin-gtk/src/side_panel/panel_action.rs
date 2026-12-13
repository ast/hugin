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
}

/// Who a part of the panel tells what the user did.
pub type ActionHandler = Rc<dyn Fn(PanelAction)>;
