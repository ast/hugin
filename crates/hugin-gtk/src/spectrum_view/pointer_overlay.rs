//! What follows the pointer over the display: a line at its frequency,
//! the frequency, the level there and the band in words, and what is
//! known of the station whose name it is on. One of the layers described in `paint`, and the
//! only one recorded again when the pointer moves.

use super::annotations::Placed;
use super::band_overlay::draw_label;
use super::paint::{TextCache, beside, fill, fill_rounded};
use crate::format::format_hz;
use crate::theme::{self, ACCENT, INK, OVERLAY_BG};
use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use std::cell::RefCell;

/// Everything the layer shows. Two equal models look the same.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Pointer {
    /// Pointer position in widget coordinates, if over the display.
    pub at: Option<(f64, f64)>,
    /// The frequency under it, as it is to be read.
    pub frequency: String,
    /// The level there in the newest row, as it is to be read; empty if
    /// there is none.
    pub level: String,
    /// The band under it, in words; empty for none.
    pub band: String,
    /// The station name it is on.
    pub label: Option<Placed>,
    /// Where the strip of bands begins: where a name's line ends.
    pub strip_top: f64,
}

/// How round the corners of what text stands on are.
const RADIUS: f32 = 4.0;

/// Where the read-out beside the pointer's line begins, below the
/// numbers of the frequency scale, and the room about its text.
const NOTE_TOP: f64 = 18.0;
const NOTE_PAD: f64 = 6.0;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct PointerOverlay {
        pub(super) model: RefCell<Pointer>,
        text: TextCache,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for PointerOverlay {
        const NAME: &'static str = "HuginPointerOverlay";
        type Type = super::PointerOverlay;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for PointerOverlay {}

    impl PointerOverlay {
        /// What is known of a station, in a box by the pointer.
        fn station(&self, snapshot: &gtk::Snapshot, label: &Placed, (x, y): (f64, f64)) {
            let widget = self.obj();
            let (width, height) = (widget.width() as f64, widget.height() as f64);
            let station = &label.station;
            let mut lines = vec![station.name.clone()];
            let mut tuning = format_hz(station.freq_hz, 1.0);
            if let Some(mode) = &station.mode {
                tuning.push_str(&format!("  ·  {}", mode.to_uppercase()));
            }
            lines.push(tuning);
            if !station.note.is_empty() {
                lines.push(station.note.clone());
            }
            lines.push(format!("{}  ·  click to tune", station.kind.name()));

            let sizes: Vec<(f64, f64)> = lines
                .iter()
                .map(|line| self.text.size(&*widget, line))
                .collect();
            let line_height = sizes.iter().map(|size| size.1).fold(0.0, f64::max);
            let box_width = sizes.iter().map(|size| size.0).fold(0.0, f64::max) + 16.0;
            let box_height = line_height * lines.len() as f64 + 12.0;
            let box_x = (x + 14.0).min(width - box_width - 2.0).max(2.0);
            let below = y + 20.0;
            let box_y = if below + box_height > height {
                y - 8.0 - box_height
            } else {
                below
            };
            fill_rounded(
                snapshot,
                (box_x - 1.0, box_y - 1.0),
                (box_width + 2.0, box_height + 2.0),
                RADIUS + 1.0,
                &theme::kind(station.kind).alpha(0.9),
            );
            fill_rounded(
                snapshot,
                (box_x, box_y),
                (box_width, box_height),
                RADIUS,
                &OVERLAY_BG.alpha(0.96),
            );
            for (index, line) in lines.iter().enumerate() {
                let alpha = if index == 0 { 1.0 } else { 0.72 };
                self.text.draw(
                    &*widget,
                    snapshot,
                    (box_x + 8.0, box_y + 6.0 + index as f64 * line_height),
                    line,
                    &INK.alpha(alpha),
                );
            }
        }
    }

    impl WidgetImpl for PointerOverlay {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let model = self.model.borrow();
            let Some((x, y)) = model.at else { return };
            let widget = self.obj();
            let (width, height) = (widget.width() as f64, widget.height() as f64);

            fill(snapshot, x, 0.0, 1.0, height, &ACCENT.alpha(0.6));
            // Beside the line: the frequency, and under it the level and
            // the band, on a ground of their own so that they can be read
            // over whatever is there.
            let lines: Vec<(&str, f32)> = [
                (model.frequency.as_str(), 1.0),
                (model.level.as_str(), 0.85),
                (model.band.as_str(), 0.85),
            ]
            .into_iter()
            .filter(|(text, _)| !text.is_empty())
            .collect();
            let sizes: Vec<(f64, f64)> = lines
                .iter()
                .map(|(text, _)| self.text.size(&*widget, text))
                .collect();
            let line_height = sizes.iter().map(|size| size.1).fold(0.0, f64::max);
            let text_width = sizes.iter().map(|size| size.0).fold(0.0, f64::max);
            if !lines.is_empty() {
                let left = beside(x, text_width + 2.0 * NOTE_PAD, width);
                fill_rounded(
                    snapshot,
                    (left, NOTE_TOP),
                    (
                        text_width + 2.0 * NOTE_PAD,
                        line_height * lines.len() as f64 + NOTE_PAD,
                    ),
                    RADIUS,
                    &OVERLAY_BG.alpha(0.82),
                );
                for (index, (text, alpha)) in lines.iter().enumerate() {
                    self.text.draw(
                        &*widget,
                        snapshot,
                        (
                            left + NOTE_PAD,
                            NOTE_TOP + NOTE_PAD / 2.0 + index as f64 * line_height,
                        ),
                        text,
                        &ACCENT.alpha(*alpha),
                    );
                }
            }

            if let Some(label) = &model.label {
                // Over the name as the band layer drew it, brighter.
                draw_label(&self.text, &*widget, snapshot, label, model.strip_top, true);
                self.station(snapshot, label, (x, y));
            }
        }
    }
}

glib::wrapper! {
    pub struct PointerOverlay(ObjectSubclass<imp::PointerOverlay>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl PointerOverlay {
    pub fn new() -> PointerOverlay {
        glib::Object::new()
    }

    /// Shows `model`. Does nothing if that is what is shown already.
    pub fn set(&self, model: Pointer) {
        let imp = self.imp();
        if *imp.model.borrow() != model {
            imp.model.replace(model);
            self.queue_draw();
        }
    }
}

impl Default for PointerOverlay {
    fn default() -> Self {
        PointerOverlay::new()
    }
}
