//! How long ago the rows of the waterfall were received, as marks down
//! its left edge. One of the layers described in `paint`: it is recorded
//! again only when the speed of the waterfall or its size changes.

use super::paint::{TextCache, fill, fill_rounded};
use crate::theme::{INK, OVERLAY_BG};
use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use std::cell::Cell;

/// Everything the layer shows. Two equal models look the same.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TimeScale {
    /// Where the waterfall begins, in widget coordinates.
    pub top: f64,
    /// How much time a pixel down the waterfall is, in seconds; zero
    /// while that is not known.
    pub seconds_per_pixel: f64,
}

/// The least distance between two marks, in pixels.
const SPACING: f64 = 70.0;

/// Steps between marks, in seconds: round on a clock.
const STEPS: [f64; 12] = [
    1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0, 1800.0, 3600.0,
];

/// A time ago as it is read: "5 s", "2 min", "1 h".
fn ago(seconds: f64) -> String {
    if seconds < 60.0 {
        format!("{seconds:.0} s")
    } else if seconds < 3600.0 {
        format!("{:.0} min", seconds / 60.0)
    } else {
        format!("{:.0} h", seconds / 3600.0)
    }
}

/// The marks down a waterfall `height` pixels high: how far down each
/// is, and what it says.
pub fn marks(seconds_per_pixel: f64, height: f64) -> Vec<(f64, String)> {
    if seconds_per_pixel <= 0.0 || !seconds_per_pixel.is_finite() {
        return Vec::new();
    }
    let least = SPACING * seconds_per_pixel;
    let Some(step) = STEPS.into_iter().find(|step| *step >= least) else {
        return Vec::new();
    };
    (1..)
        .map(|count| count as f64 * step)
        .map(|seconds| (seconds / seconds_per_pixel, ago(seconds)))
        .take_while(|(y, _)| *y < height)
        .collect()
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct TimeOverlay {
        pub(super) scale: Cell<TimeScale>,
        text: TextCache,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for TimeOverlay {
        const NAME: &'static str = "HuginTimeOverlay";
        type Type = super::TimeOverlay;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for TimeOverlay {}

    impl WidgetImpl for TimeOverlay {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let scale = self.scale.get();
            let widget = self.obj();
            let height = widget.height() as f64 - scale.top;
            for (y, text) in marks(scale.seconds_per_pixel, height) {
                let y = scale.top + y;
                let (width, line) = self.text.size(&*widget, &text);
                // A short line at the edge, and the time on a ground of
                // its own: the waterfall under it may be of any colour.
                fill(snapshot, 0.0, y, 5.0, 1.0, &INK.alpha(0.7));
                fill_rounded(
                    snapshot,
                    (7.0, y - line / 2.0),
                    (width + 8.0, line),
                    3.0,
                    &OVERLAY_BG.alpha(0.62),
                );
                self.text.draw(
                    &*widget,
                    snapshot,
                    (11.0, y - line / 2.0),
                    &text,
                    &INK.alpha(0.78),
                );
            }
        }
    }
}

glib::wrapper! {
    pub struct TimeOverlay(ObjectSubclass<imp::TimeOverlay>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl TimeOverlay {
    pub fn new() -> TimeOverlay {
        glib::Object::new()
    }

    /// Shows `scale`. Does nothing if that is what is shown already.
    pub fn set(&self, scale: TimeScale) {
        if self.imp().scale.replace(scale) != scale {
            self.queue_draw();
        }
    }
}

impl Default for TimeOverlay {
    fn default() -> Self {
        TimeOverlay::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_are_round_times_apart() {
        // Twenty rows a second, a row a pixel: 70 pixels are 3.5 s, so
        // every five seconds, a hundred pixels apart.
        let marks = marks(0.05, 450.0);
        let said: Vec<&str> = marks.iter().map(|(_, text)| text.as_str()).collect();
        assert_eq!(said, ["5 s", "10 s", "15 s", "20 s"]);
        assert_eq!(marks[0].0, 100.0);
        assert_eq!(marks[3].0, 400.0);
    }

    #[test]
    fn slow_waterfalls_are_marked_in_minutes() {
        // A row a second.
        let marks = marks(1.0, 400.0);
        let said: Vec<&str> = marks.iter().map(|(_, text)| text.as_str()).collect();
        assert_eq!(said, ["2 min", "4 min", "6 min"]);
    }

    #[test]
    fn nothing_is_marked_before_the_speed_is_known() {
        assert!(marks(0.0, 400.0).is_empty());
        assert!(marks(f64::NAN, 400.0).is_empty());
        // Nor when the waterfall is too low for a single mark.
        assert!(marks(0.05, 90.0).is_empty());
    }
}
