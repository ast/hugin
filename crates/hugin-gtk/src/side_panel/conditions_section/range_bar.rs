//! Shortwave as a bar from 0 to 30 MHz, with the part that is estimated
//! to carry over long distances filled in: the answer to "where should I
//! be listening" before any number is read.

use crate::theme::GOOD;
use gtk::glib;
use gtk::subclass::prelude::*;
use gtk::{gdk, graphene, prelude::*};
use std::cell::Cell;

/// The bar covers this much, in Hz.
const TOP_HZ: f64 = 30e6;

/// Height of the bar and of the marks under it, in pixels.
const BAR: f32 = 10.0;
const MARKS: f32 = 4.0;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct RangeBar {
        /// The lowest and highest frequency that carry, in Hz.
        pub(super) range: Cell<Option<(f64, f64)>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for RangeBar {
        const NAME: &'static str = "HuginRangeBar";
        type Type = super::RangeBar;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for RangeBar {}

    impl WidgetImpl for RangeBar {
        fn measure(&self, orientation: gtk::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            match orientation {
                gtk::Orientation::Vertical => {
                    let height = (BAR + MARKS) as i32;
                    (height, height, -1, -1)
                }
                _ => (60, 200, -1, -1),
            }
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let widget = self.obj();
            let width = widget.width() as f32;
            let ink = widget.color();
            let faint = |alpha: f32| gdk::RGBA::new(ink.red(), ink.green(), ink.blue(), alpha);
            // The whole of shortwave, faint; a mark every ten megahertz.
            snapshot.append_color(&faint(0.10), &graphene::Rect::new(0.0, 0.0, width, BAR));
            for mhz in [0.0f32, 10.0, 20.0, 30.0] {
                let x = (mhz / 30.0 * width).min(width - 1.0);
                snapshot.append_color(&faint(0.35), &graphene::Rect::new(x, BAR, 1.0, MARKS));
            }
            if let Some((lo_hz, hi_hz)) = self.range.get() {
                let x_of = |hz: f64| (hz / TOP_HZ).clamp(0.0, 1.0) as f32 * width;
                let (x0, x1) = (x_of(lo_hz), x_of(hi_hz));
                snapshot.append_color(
                    &GOOD.alpha(0.85),
                    &graphene::Rect::new(x0, 0.0, (x1 - x0).max(2.0), BAR),
                );
            }
        }
    }
}

glib::wrapper! {
    pub struct RangeBar(ObjectSubclass<imp::RangeBar>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl RangeBar {
    pub fn new() -> RangeBar {
        glib::Object::new()
    }

    /// Shows the frequencies that carry, from and to in Hz; `None` when
    /// that is not known.
    pub fn set(&self, range: Option<(f64, f64)>) {
        if self.imp().range.replace(range) != range {
            self.queue_draw();
        }
    }
}

impl Default for RangeBar {
    fn default() -> Self {
        RangeBar::new()
    }
}
