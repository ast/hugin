//! What is said of the selected channel on the display: its frequency
//! on a flag at its line, and, while an edge of its passband is dragged,
//! where that edge is and how wide the passband has become. One of the
//! layers described in `paint`; the line and the passband themselves are
//! drawn by the `Markers` pass.

use super::paint::{TextCache, fill_rounded};
use crate::theme::{INK, OVERLAY_BG, SELECTED};
use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use std::cell::RefCell;

/// Everything the layer shows. Two equal models look the same.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ChannelModel {
    /// Where the channel's line is, in widget coordinates, and its
    /// frequency as it is to be read.
    pub flag: Option<(f64, String)>,
    /// Where the edge being dragged is, and what is said of it.
    pub edge: Option<(f64, String)>,
}

/// Room about the text on a flag, sideways, in pixels.
const PAD: f64 = 5.0;

/// How round the corners are.
const RADIUS: f32 = 3.0;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct ChannelOverlay {
        pub(super) model: RefCell<ChannelModel>,
        text: TextCache,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ChannelOverlay {
        const NAME: &'static str = "HuginChannelOverlay";
        type Type = super::ChannelOverlay;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for ChannelOverlay {}

    impl WidgetImpl for ChannelOverlay {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let model = self.model.borrow();
            let widget = self.obj();
            let width = widget.width() as f64;
            // Under the numbers of the frequency scale, one line each.
            let (_, line) = self.text.size(&*widget, "0");
            let notes = [
                (&model.flag, 1.0 + line + 2.0, SELECTED.alpha(0.92)),
                (
                    &model.edge,
                    1.0 + 2.0 * (line + 2.0) + 2.0,
                    OVERLAY_BG.alpha(0.9),
                ),
            ];
            for (note, top, ground) in notes {
                let Some((x, text)) = note else { continue };
                if !(0.0..=width).contains(x) {
                    continue;
                }
                let (text_width, _) = self.text.size(&*widget, text);
                let box_width = text_width + 2.0 * PAD;
                // Against the line, on the side there is room.
                let left = if x + box_width > width - 2.0 {
                    (x - box_width).max(2.0)
                } else {
                    *x
                };
                fill_rounded(
                    snapshot,
                    (left, top),
                    (box_width, line + 2.0),
                    RADIUS,
                    &ground,
                );
                self.text.draw(
                    &*widget,
                    snapshot,
                    (left + PAD, top + 1.0),
                    text,
                    &INK.alpha(0.96),
                );
            }
        }
    }
}

glib::wrapper! {
    pub struct ChannelOverlay(ObjectSubclass<imp::ChannelOverlay>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl ChannelOverlay {
    pub fn new() -> ChannelOverlay {
        glib::Object::new()
    }

    /// Shows `model`. Does nothing if that is what is shown already.
    pub fn set(&self, model: ChannelModel) {
        let imp = self.imp();
        if *imp.model.borrow() != model {
            imp.model.replace(model);
            self.queue_draw();
        }
    }
}

impl Default for ChannelOverlay {
    fn default() -> Self {
        ChannelOverlay::new()
    }
}

/// What is said of a passband edge `offset_hz` from the channel's
/// frequency, of a passband `width_hz` wide: "+2.85 kHz  ·  2.7 kHz wide".
pub fn edge_note(offset_hz: f64, width_hz: f64) -> String {
    use crate::format::format_width;
    let sign = if offset_hz > 0.0 { "+" } else { "" };
    format!(
        "{sign}{}  ·  {} wide",
        format_width(offset_hz),
        format_width(width_hz)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_edge_is_told_with_the_width() {
        assert_eq!(edge_note(2850.0, 2700.0), "+2.85 kHz  ·  2.7 kHz wide");
        assert_eq!(edge_note(-300.0, 600.0), "-300 Hz  ·  600 Hz wide");
        assert_eq!(edge_note(0.0, 3000.0), "0 Hz  ·  3 kHz wide");
    }
}
