//! The band plan drawn over the display: a strip of bands along the
//! bottom of the plot and the names of known frequencies. One of the
//! layers described in `paint`.
//!
//! Where things go is worked out in `annotations`; this draws it. What
//! follows the pointer is not here but in `pointer_overlay`, so that
//! moving the pointer leaves this layer as it was recorded.

use super::annotations::{Annotations, LABEL_HEIGHT, LABEL_PAD, LANE_HEIGHT, Placed};
use super::paint::{TextCache, fill};
use gtk::glib;
use gtk::subclass::prelude::*;
use gtk::{gdk, prelude::*};
use hugin_bandplan::Kind;
use std::cell::RefCell;
use std::rc::Rc;

/// Everything the layer shows. Two equal models look the same.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BandModel {
    pub annotations: Rc<Annotations>,
    /// Height of the spectrum plot in widget coordinates.
    pub plot_height: f64,
}

/// The colour a kind of band or station is shown in.
pub fn kind_color(kind: Kind, alpha: f32) -> gdk::RGBA {
    let (red, green, blue) = match kind {
        Kind::Amateur => (0.30, 0.75, 0.40),
        Kind::Broadcast => (0.92, 0.56, 0.20),
        Kind::Time => (0.86, 0.84, 0.36),
        Kind::Beacon => (0.80, 0.46, 0.86),
        Kind::Digital => (0.36, 0.76, 0.92),
        Kind::Aero => (0.42, 0.56, 0.96),
        Kind::Marine => (0.24, 0.70, 0.74),
        Kind::Utility => (0.72, 0.72, 0.72),
        Kind::Cb => (0.86, 0.42, 0.42),
        Kind::Bookmark => (1.00, 0.85, 0.30),
        Kind::Other => (0.60, 0.60, 0.66),
    };
    gdk::RGBA::new(red, green, blue, alpha)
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
        &kind_color(kind, tick),
    );
    fill(
        snapshot,
        label.left,
        top,
        label.width,
        LABEL_HEIGHT,
        &gdk::RGBA::new(0.05, 0.06, 0.08, back),
    );
    fill(
        snapshot,
        label.left,
        top,
        label.width,
        2.0,
        &kind_color(kind, 0.95),
    );
    text.draw(
        widget,
        snapshot,
        (label.left + LABEL_PAD, top + 1.0),
        &label.station.name,
        &gdk::RGBA::new(1.0, 1.0, 1.0, 0.92),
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

            let ink = gdk::RGBA::new(1.0, 1.0, 1.0, 0.92);
            let divider = gdk::RGBA::new(0.0, 0.0, 0.0, 0.45);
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
                    &kind_color(bar.kind, 0.42),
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
