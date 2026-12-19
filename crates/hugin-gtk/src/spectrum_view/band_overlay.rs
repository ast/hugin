//! The band plan drawn over the display: a strip of bands along the
//! bottom of the plot and the names of known frequencies. One of the
//! layers described in `paint`.
//!
//! Where things go is worked out in `annotations`; this draws it. What
//! follows the pointer is not here but in `pointer_overlay`, so that
//! moving the pointer leaves this layer as it was recorded.

use super::annotations::{Annotations, LABEL_HEIGHT, LABEL_PAD, LANE_HEIGHT, Placed};
use super::paint::{TextCache, fill};
use crate::theme::{self, INK, OVERLAY_BG, SHADE};
use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;

/// Everything the layer shows. Two equal models look the same.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BandModel {
    pub annotations: Rc<Annotations>,
    /// Height of the spectrum plot in widget coordinates.
    pub plot_height: f64,
}

/// Draws the name of a station with the line from it down to the bands,
/// which begin at `strip_top`; brighter if the pointer is on it.
pub fn draw_label(
    text: &TextCache,
    widget: &impl IsA<gtk::Widget>,
    snapshot: &gtk::Snapshot,
    label: &Placed,
    strip_top: f64,
    pointed_at: bool,
) {
    let kind = label.station.kind;
    let top = label.top();
    let (tick, back) = if pointed_at { (0.8, 0.9) } else { (0.3, 0.6) };
    fill(
        snapshot,
        label.tick,
        top,
        1.0,
        (strip_top - top).max(LABEL_HEIGHT),
        &theme::kind(kind).alpha(tick),
    );
    fill(
        snapshot,
        label.left,
        top,
        label.width,
        LABEL_HEIGHT,
        &OVERLAY_BG.alpha(back),
    );
    fill(
        snapshot,
        label.left,
        top,
        label.width,
        2.0,
        &theme::kind(kind).alpha(0.95),
    );
    text.draw(
        widget,
        snapshot,
        (label.left + LABEL_PAD, top + 1.0),
        &label.station.name,
        &INK.alpha(0.92),
    );
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct BandOverlay {
        pub(super) model: RefCell<BandModel>,
        pub(super) text: TextCache,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for BandOverlay {
        const NAME: &'static str = "HuginBandOverlay";
        type Type = super::BandOverlay;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for BandOverlay {}

    impl WidgetImpl for BandOverlay {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let model = self.model.borrow();
            let widget = self.obj();
            let annotations = &model.annotations;

            let strip_top = model.plot_height - annotations.strip_height();
            for label in &annotations.labels {
                draw_label(&self.text, &*widget, snapshot, label, strip_top, false);
            }

            let ink = INK.alpha(0.92);
            let divider = SHADE.alpha(0.45);
            for bar in &annotations.bars {
                let y = model.plot_height - (bar.lane + 1) as f64 * LANE_HEIGHT;
                if y < 0.0 {
                    continue;
                }
                fill(
                    snapshot,
                    bar.x0,
                    y,
                    bar.x1 - bar.x0,
                    LANE_HEIGHT - 1.0,
                    &theme::kind(bar.kind).alpha(0.42),
                );
                for x in &bar.dividers {
                    fill(snapshot, *x, y, 1.0, LANE_HEIGHT - 1.0, &divider);
                }
                for (x, name) in &bar.texts {
                    self.text
                        .draw(&*widget, snapshot, (*x, y + 1.0), name, &ink);
                }
            }
        }
    }
}

glib::wrapper! {
    pub struct BandOverlay(ObjectSubclass<imp::BandOverlay>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl BandOverlay {
    pub fn new() -> BandOverlay {
        glib::Object::new()
    }

    /// Shows `model`. Does nothing if that is what is shown already.
    pub fn set(&self, model: BandModel) {
        let imp = self.imp();
        // The same layout as before is the usual case, and told at once.
        let same = Rc::ptr_eq(&imp.model.borrow().annotations, &model.annotations)
            && imp.model.borrow().plot_height == model.plot_height;
        if !same && *imp.model.borrow() != model {
            imp.model.replace(model);
            self.queue_draw();
        }
    }

    /// The width a name takes when drawn here, in pixels.
    pub fn measure(&self, text: &str) -> f64 {
        self.imp().text.size(self, text).0
    }
}

impl Default for BandOverlay {
    fn default() -> Self {
        BandOverlay::new()
    }
}
