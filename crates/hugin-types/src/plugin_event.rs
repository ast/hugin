use crate::{ParamValue, PlotKind, StreamTime};
use serde::{Deserialize, Serialize};

/// Output of a decoder or analyzer plugin.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum PluginEvent {
    /// Decoded text, appended to the plugin's text view.
    Text { t: StreamTime, text: String },
    /// One decoded message or frame with named fields.
    Message {
        t_start: StreamTime,
        t_end: StreamTime,
        summary: String,
        fields: Vec<(String, ParamValue)>,
    },
    /// A named status value; the latest one replaces earlier ones.
    Status { key: String, value: ParamValue },
    /// A time/frequency region to mark on the waterfall.
    Marker {
        t_start: StreamTime,
        t_end: StreamTime,
        f_lo: f64,
        f_hi: f64,
        label: String,
    },
    /// Plot data; the latest one for a given `plot` replaces earlier ones.
    Plot {
        plot: u16,
        kind: PlotKind,
        x0: f32,
        dx: f32,
        data: Vec<f32>,
    },
    /// Raw decoded bytes.
    Bytes { tag: String, data: Vec<u8> },
}
