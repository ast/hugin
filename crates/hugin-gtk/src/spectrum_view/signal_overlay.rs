//! The signals the engine found, marked on the display: a short bar over
//! each at the top of the waterfall, brightest where nothing is known of
//! it. One of the layers described in `paint`.

use super::paint::fill;
use gtk::glib;
use gtk::subclass::prelude::*;
use gtk::{gdk, prelude::*};
use std::cell::RefCell;

/// How a signal is marked, by what is known of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// The band plan names it: faint.
    Known,
    /// Seen there before: plain.
    Seen,
    /// Not seen before: bright.
    New,
}

/// Everything the layer shows. Two equal models look the same.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SignalMarks {
    /// Left and right end of each mark in pixels, and how it is marked.
    pub marks: Vec<(f64, f64, Tone)>,
    /// Where the marks are drawn: just under the plot.
    pub top: f64,
}

/// Height of a mark, in pixels.
const HEIGHT: f64 = 5.0;

/// A mark is at least this wide, so that a carrier can be seen.
const MIN_WIDTH: f64 = 4.0;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct SignalOverlay {
        pub(super) model: RefCell<SignalMarks>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for SignalOverlay {
        const NAME: &'static str = "HuginSignalOverlay";
        type Type = super::SignalOverlay;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for SignalOverlay {}

    impl WidgetImpl for SignalOverlay {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let model = self.model.borrow();
            for &(x0, x1, tone) in &model.marks {
                let color = match tone {
                    Tone::Known => gdk::RGBA::new(0.75, 0.75, 0.78, 0.45),
                    Tone::Seen => gdk::RGBA::new(0.45, 0.72, 1.0, 0.85),
                    Tone::New => gdk::RGBA::new(1.0, 0.35, 0.80, 1.0),
                };
                let width = (x1 - x0).max(MIN_WIDTH);
                let left = (x0 + x1 - width) / 2.0;
                fill(snapshot, left, model.top + 2.0, width, HEIGHT, &color);
            }
        }
    }
}

glib::wrapper! {
    pub struct SignalOverlay(ObjectSubclass<imp::SignalOverlay>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl SignalOverlay {
    pub fn new() -> SignalOverlay {
        glib::Object::new()
    }

    /// Shows `model`. Does nothing if that is what is shown already.
    pub fn set(&self, model: SignalMarks) {
        let imp = self.imp();
        if *imp.model.borrow() != model {
            imp.model.replace(model);
            self.queue_draw();
        }
    }
}

impl Default for SignalOverlay {
    fn default() -> Self {
        SignalOverlay::new()
    }
}
