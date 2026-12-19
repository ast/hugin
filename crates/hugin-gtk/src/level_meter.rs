//! How strong the signal listened to is, as a bar: its level after the
//! channel filter, in dBFS, with a mark at the strongest it has lately
//! been. Not S-units: the receiver is not calibrated.

use crate::theme::{INK, TRACE};
use gtk::glib;
use gtk::subclass::prelude::*;
use gtk::{graphene, prelude::*};
use std::cell::Cell;
use std::time::{Duration, Instant};

/// The levels at the ends of the bar, in dBFS.
const RANGE_DB: (f32, f32) = (-140.0, 0.0);

/// How long the mark stays at a level the signal has left.
const PEAK_HELD: Duration = Duration::from_millis(1500);

/// Size of the bar in pixels.
const WIDTH: i32 = 120;
const HEIGHT: i32 = 8;

/// How far along the bar a level is, from 0 to 1.
pub fn share(dbfs: f32) -> f32 {
    ((dbfs - RANGE_DB.0) / (RANGE_DB.1 - RANGE_DB.0)).clamp(0.0, 1.0)
}

/// The mark after a new level: at the level if that is stronger or the
/// mark has stood its time, else where it was.
pub fn peak_after(peak: Option<(f32, Instant)>, dbfs: f32, now: Instant) -> (f32, Instant) {
    match peak {
        Some((held, since)) if held > dbfs && now.duration_since(since) < PEAK_HELD => {
            (held, since)
        }
        _ => (dbfs, now),
    }
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct LevelMeter {
        pub(super) level: Cell<Option<f32>>,
        pub(super) peak: Cell<Option<(f32, Instant)>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for LevelMeter {
        const NAME: &'static str = "HuginLevelMeter";
        type Type = super::LevelMeter;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for LevelMeter {}

    impl WidgetImpl for LevelMeter {
        fn measure(&self, orientation: gtk::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            match orientation {
                gtk::Orientation::Vertical => (HEIGHT, HEIGHT, -1, -1),
                _ => (WIDTH, WIDTH, -1, -1),
            }
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let widget = self.obj();
            let (width, height) = (widget.width() as f32, widget.height() as f32);
            snapshot.append_color(
                &INK.alpha(0.10),
                &graphene::Rect::new(0.0, 0.0, width, height),
            );
            // A mark every twenty decibels, to read the bar against.
            let mut dbfs = RANGE_DB.0 + 20.0;
            while dbfs < RANGE_DB.1 {
                let x = (share(dbfs) * width).round();
                snapshot.append_color(&INK.alpha(0.16), &graphene::Rect::new(x, 0.0, 1.0, height));
                dbfs += 20.0;
            }
            let Some(level) = self.level.get() else {
                return;
            };
            snapshot.append_color(
                &TRACE.alpha(0.85),
                &graphene::Rect::new(0.0, 0.0, (share(level) * width).round(), height),
            );
            if let Some((peak, _)) = self.peak.get() {
                let x = (share(peak) * width).round().min(width - 2.0);
                snapshot.append_color(&INK.alpha(0.9), &graphene::Rect::new(x, 0.0, 2.0, height));
            }
        }
    }
}

glib::wrapper! {
    pub struct LevelMeter(ObjectSubclass<imp::LevelMeter>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl LevelMeter {
    pub fn new() -> LevelMeter {
        glib::Object::new()
    }

    /// Shows a level in dBFS, or with `None` that there is none.
    pub fn set(&self, level: Option<f32>) {
        let imp = self.imp();
        let peak = level.map(|dbfs| peak_after(imp.peak.get(), dbfs, Instant::now()));
        if imp.level.replace(level) != level || imp.peak.replace(peak) != peak {
            self.queue_draw();
        }
    }
}

impl Default for LevelMeter {
    fn default() -> Self {
        LevelMeter::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bar_runs_over_its_range() {
        assert_eq!(share(-140.0), 0.0);
        assert_eq!(share(-70.0), 0.5);
        assert_eq!(share(0.0), 1.0);
        assert_eq!(share(-200.0), 0.0);
        assert_eq!(share(10.0), 1.0);
    }

    #[test]
    fn the_mark_stays_a_while_where_the_signal_was() {
        let start = Instant::now();
        let peak = peak_after(None, -60.0, start);
        assert_eq!(peak, (-60.0, start));
        // Weaker, soon after: the mark stays.
        let soon = start + Duration::from_millis(500);
        assert_eq!(peak_after(Some(peak), -80.0, soon), peak);
        // Stronger: it follows at once.
        assert_eq!(peak_after(Some(peak), -40.0, soon), (-40.0, soon));
        // Weaker, after its time: it comes down.
        let late = start + Duration::from_secs(2);
        assert_eq!(peak_after(Some(peak), -80.0, late), (-80.0, late));
    }
}
