//! The colours and measures of the program, each with a name and in one
//! place: what the shaders draw, what the layers over them draw and what
//! the style sheet says all come from here, so that one meaning has one
//! colour, and the same kind of distance is the same everywhere.

use gtk::gdk;
use hugin_bandplan::Kind;

/// Between things that belong together: the rows of a section, the
/// parts of a row.
pub const GAP: i32 = 6;
/// Between things that stand apart: a control and its neighbour in a bar.
pub const GAP_WIDE: i32 = 12;
/// From the edge of the window, a bar or the panel to what is in it.
pub const MARGIN: i32 = 10;
/// How wide a control in a row of the panel is, so that the controls
/// stand in a column.
pub const CONTROL_WIDTH: i32 = 132;

/// A colour without its opacity, which is chosen where it is used.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rgb(pub f32, pub f32, pub f32);

impl Rgb {
    /// The colour, this opaque.
    pub fn alpha(self, alpha: f32) -> gdk::RGBA {
        gdk::RGBA::new(self.0, self.1, self.2, alpha)
    }

    /// As a shader takes it.
    pub fn array(self) -> [f32; 3] {
        [self.0, self.1, self.2]
    }

    /// As a style sheet takes it: `#rrggbb`.
    pub fn css(self) -> String {
        let byte = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
        format!(
            "#{:02x}{:02x}{:02x}",
            byte(self.0),
            byte(self.1),
            byte(self.2)
        )
    }
}

/// Behind the spectrum, and where the waterfall has nothing to show.
pub const PLOT_BG: Rgb = Rgb(0.045, 0.05, 0.065);
/// Behind text that lies over the display.
pub const OVERLAY_BG: Rgb = Rgb(0.06, 0.07, 0.09);
/// Text, grid and lines; dimmed by its opacity.
pub const INK: Rgb = Rgb(1.0, 1.0, 1.0);
/// Between things that lie side by side on a colour.
pub const SHADE: Rgb = Rgb(0.0, 0.0, 0.0);
/// The spectrum's curve.
pub const TRACE: Rgb = Rgb(0.62, 0.88, 1.0);
/// What the user points at, types or has marked for themselves.
pub const ACCENT: Rgb = Rgb(1.0, 0.86, 0.36);
/// The channel that is listened to.
pub const SELECTED: Rgb = Rgb(1.0, 0.35, 0.25);
/// What is there without being of any particular kind.
pub const NEUTRAL: Rgb = Rgb(0.60, 0.60, 0.66);
/// Where the keyboard is.
pub const FOCUS: Rgb = Rgb(0.35, 0.6, 1.0);
/// Open, usable, as it should be.
pub const GOOD: Rgb = Rgb(0.20, 0.82, 0.48);
/// Worth a look before relying on it.
pub const CAUTION: Rgb = Rgb(0.965, 0.827, 0.176);
/// Wrong, or about to be.
pub const WARNING: Rgb = Rgb(1.0, 0.48, 0.39);

/// The colour a kind of band or station is shown in.
pub fn kind(kind: Kind) -> Rgb {
    match kind {
        Kind::Amateur => Rgb(0.30, 0.75, 0.40),
        Kind::Broadcast => Rgb(0.92, 0.56, 0.20),
        Kind::Time => Rgb(0.86, 0.84, 0.36),
        Kind::Beacon => Rgb(0.80, 0.46, 0.86),
        Kind::Digital => Rgb(0.36, 0.76, 0.92),
        Kind::Aero => Rgb(0.42, 0.56, 0.96),
        Kind::Marine => Rgb(0.24, 0.70, 0.74),
        Kind::Utility => Rgb(0.72, 0.72, 0.72),
        Kind::Cb => Rgb(0.86, 0.42, 0.42),
        Kind::Bookmark => ACCENT,
        Kind::Other => NEUTRAL,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_colour_is_written_for_the_style_sheet() {
        assert_eq!(INK.css(), "#ffffff");
        assert_eq!(GOOD.css(), "#33d17a");
        assert_eq!(Rgb(2.0, -1.0, 0.5).css(), "#ff0080");
    }
}
