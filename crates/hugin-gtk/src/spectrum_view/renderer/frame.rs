use crate::spectrum_view::view::View;

/// What every pass needs to know of the frame being drawn: its size, the
/// frequencies across it, and where the plot ends and the waterfall
/// begins.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    /// Size of the viewport in device pixels.
    pub width: i32,
    pub height: i32,
    /// Height of the spectrum plot at the top, in device pixels.
    pub plot_height: f32,
    /// Device pixels to a pixel of the layers drawn over this: lines are
    /// made this much wider, to look as wide as theirs.
    pub scale: f32,
    pub view: View,
    /// Frequencies are handed to the shaders relative to this, because
    /// 32-bit floats cannot hold an absolute radio frequency to the hertz.
    pub origin_hz: f64,
}

impl Frame {
    /// A frequency as the shaders get it.
    pub fn relative(&self, freq_hz: f64) -> f32 {
        (freq_hz - self.origin_hz) as f32
    }
}
