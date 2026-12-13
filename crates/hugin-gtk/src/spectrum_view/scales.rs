//! The frequency and level scales, grid and pointer read-out drawn over the
//! GL display.
//!
//! This is a widget that emits GTK render nodes instead of painting with
//! Cairo: lines are colour rectangles and labels are text nodes, all drawn
//! by GTK's renderer on the GPU, with glyphs coming from its texture atlas.
//! Nothing is rasterised on the CPU and nothing is uploaded when the overlay
//! changes. The nodes are only recorded again when what they show changes.

use super::view::View;
use crate::format::{format_hz, nice_step};
use gtk::glib;
use gtk::subclass::prelude::*;
use gtk::{gdk, graphene, pango, prelude::*};
use std::cell::RefCell;
use std::collections::HashMap;

/// Everything the overlay shows. Two equal models look the same.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Scales {
    pub view: Option<View>,
    /// Levels at the bottom and top of the plot, in whole dBFS.
    pub db_range: (i32, i32),
    /// Height of the spectrum plot in widget coordinates.
    pub plot_height: f64,
    /// Horizontal pointer position in widget coordinates, if over the display.
    pub pointer_x: Option<f64>,
}

/// Distance in dB between level grid lines for a plot `range_db` high.
fn level_step(range_db: f64) -> f64 {
    [1.0, 2.0, 5.0, 10.0, 20.0]
        .into_iter()
        .find(|step| range_db / step <= 8.0)
        .unwrap_or(50.0)
}

/// Text layouts kept between frames before the cache is emptied.
const MAX_CACHED_LAYOUTS: usize = 256;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct ScaleOverlay {
        pub(super) scales: RefCell<Scales>,
        /// Shaped text by content: labels repeat from frame to frame.
        layouts: RefCell<HashMap<String, pango::Layout>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ScaleOverlay {
        const NAME: &'static str = "HuginScaleOverlay";
        type Type = super::ScaleOverlay;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for ScaleOverlay {}

    impl ScaleOverlay {
        fn text(&self, snapshot: &gtk::Snapshot, x: f64, y: f64, text: &str, color: &gdk::RGBA) {
            let mut layouts = self.layouts.borrow_mut();
            if layouts.len() > MAX_CACHED_LAYOUTS {
                layouts.clear();
            }
            let layout = layouts.entry(text.to_string()).or_insert_with(|| {
                let layout = self.obj().create_pango_layout(Some(text));
                let attributes = pango::AttrList::new();
                attributes.insert(pango::AttrFloat::new_scale(0.82));
                layout.set_attributes(Some(&attributes));
                layout
            });
            snapshot.save();
            snapshot.translate(&graphene::Point::new(x.round() as f32, y.round() as f32));
            snapshot.append_layout(layout, color);
            snapshot.restore();
        }

        fn line(
            snapshot: &gtk::Snapshot,
            x: f64,
            y: f64,
            width: f64,
            height: f64,
            color: &gdk::RGBA,
        ) {
            let bounds = graphene::Rect::new(
                x.round() as f32,
                y.round() as f32,
                width as f32,
                height as f32,
            );
            snapshot.append_color(color, &bounds);
        }
    }

    impl WidgetImpl for ScaleOverlay {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let scales = *self.scales.borrow();
            let Some(view) = scales.view else { return };
            let widget = self.obj();
            let (width, height) = (widget.width() as f64, widget.height() as f64);
            let plot_height = scales.plot_height;

            let grid = gdk::RGBA::new(1.0, 1.0, 1.0, 0.10);
            let frequency_label = gdk::RGBA::new(1.0, 1.0, 1.0, 0.75);
            let level_label = gdk::RGBA::new(1.0, 1.0, 1.0, 0.55);

            // Frequency grid: a round step that gives about eight divisions.
            let step = nice_step(view.span_hz / 8.0);
            let mut freq = (view.f_lo() / step).ceil() * step;
            while freq < view.f_hi() {
                let x = (freq - view.f_lo()) / view.span_hz * width;
                Self::line(snapshot, x, 0.0, 1.0, plot_height, &grid);
                // At the top, clear of the noise floor at the bottom.
                self.text(
                    snapshot,
                    x + 4.0,
                    1.0,
                    &format_hz(freq, step),
                    &frequency_label,
                );
                freq += step;
            }

            // Level grid: a round step that gives at most eight divisions.
            let (db_min, db_max) = (scales.db_range.0 as f64, scales.db_range.1 as f64);
            if db_max > db_min {
                let step = level_step(db_max - db_min);
                let mut db = (db_max / step).floor() * step;
                while db > db_min {
                    let y = (db_max - db) / (db_max - db_min) * plot_height;
                    Self::line(snapshot, 0.0, y, width, 1.0, &grid);
                    // Below the frequency labels.
                    if y > 32.0 {
                        self.text(
                            snapshot,
                            4.0,
                            y - 15.0,
                            &format!("{db:.0} dBFS"),
                            &level_label,
                        );
                    }
                    db -= step;
                }
            }

            // Edge between plot and waterfall.
            let edge = gdk::RGBA::new(1.0, 1.0, 1.0, 0.25);
            Self::line(snapshot, 0.0, plot_height, width, 1.0, &edge);

            if let Some(x) = scales.pointer_x {
                Self::line(
                    snapshot,
                    x,
                    0.0,
                    1.0,
                    height,
                    &gdk::RGBA::new(1.0, 0.85, 0.3, 0.6),
                );
                let label = format_hz(view.freq_at(x / width), view.span_hz / width);
                let label_x = if x > width - 130.0 {
                    x - 125.0
                } else {
                    x + 6.0
                };
                self.text(
                    snapshot,
                    label_x,
                    16.0,
                    &label,
                    &gdk::RGBA::new(1.0, 0.9, 0.5, 1.0),
                );
            }
        }
    }
}

glib::wrapper! {
    pub struct ScaleOverlay(ObjectSubclass<imp::ScaleOverlay>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl ScaleOverlay {
    pub fn new() -> ScaleOverlay {
        glib::Object::new()
    }

    /// Shows `scales`. Does nothing if that is what is shown already.
    pub fn set(&self, scales: Scales) {
        if self.imp().scales.replace(scales) != scales {
            self.queue_draw();
        }
    }
}

impl Default for ScaleOverlay {
    fn default() -> Self {
        ScaleOverlay::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn level_grid_follows_the_range() {
        assert_eq!(level_step(130.0), 20.0);
        assert_eq!(level_step(80.0), 10.0);
        assert_eq!(level_step(40.0), 5.0);
        assert_eq!(level_step(10.0), 2.0);
        assert_eq!(level_step(200.0), 50.0);
    }
}
