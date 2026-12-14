//! The band plan drawn over the display: a strip of bands along the bottom
//! of the plot, the names of known frequencies, and what is known of the
//! place under the pointer.
//!
//! Like the scales, this emits GTK render nodes and is only recorded
//! again when what it shows changes. Where things go is worked out in
//! `annotations`; this draws it.

use super::annotations::{Annotations, LABEL_HEIGHT, LABEL_PAD, LANE_HEIGHT};
use crate::format::format_hz;
use gtk::glib;
use gtk::subclass::prelude::*;
use gtk::{gdk, graphene, pango, prelude::*};
use hugin_bandplan::Kind;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// Everything the overlay shows. Two equal models look the same.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BandModel {
    pub annotations: Rc<Annotations>,
    /// Height of the spectrum plot in widget coordinates.
    pub plot_height: f64,
    /// Pointer position in widget coordinates, if over the display.
    pub pointer: Option<(f64, f64)>,
    /// The label under the pointer.
    pub hover: Option<usize>,
    /// The band under the pointer, in words; empty for none.
    pub here: String,
}

/// Text layouts kept between frames before the cache is emptied.
const MAX_CACHED_LAYOUTS: usize = 512;

/// The colour a kind of band or station is shown in.
fn kind_color(kind: Kind, alpha: f32) -> gdk::RGBA {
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

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct BandOverlay {
        pub(super) model: RefCell<BandModel>,
        /// Shaped text by content: names repeat from frame to frame.
        layouts: RefCell<HashMap<String, pango::Layout>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for BandOverlay {
        const NAME: &'static str = "HuginBandOverlay";
        type Type = super::BandOverlay;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for BandOverlay {}

    impl BandOverlay {
        fn layout(&self, text: &str) -> pango::Layout {
            let mut layouts = self.layouts.borrow_mut();
            if layouts.len() > MAX_CACHED_LAYOUTS {
                layouts.clear();
            }
            layouts
                .entry(text.to_string())
                .or_insert_with(|| {
                    let layout = self.obj().create_pango_layout(Some(text));
                    let attributes = pango::AttrList::new();
                    attributes.insert(pango::AttrFloat::new_scale(0.82));
                    layout.set_attributes(Some(&attributes));
                    layout
                })
                .clone()
        }

        /// Width and height of a text as drawn, in pixels.
        pub(super) fn size(&self, text: &str) -> (f64, f64) {
            let (width, height) = self.layout(text).pixel_size();
            (width as f64, height as f64)
        }

        fn text(&self, snapshot: &gtk::Snapshot, x: f64, y: f64, text: &str, color: &gdk::RGBA) {
            let layout = self.layout(text);
            snapshot.save();
            snapshot.translate(&graphene::Point::new(x.round() as f32, y.round() as f32));
            snapshot.append_layout(&layout, color);
            snapshot.restore();
        }

        fn fill(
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
                width.max(1.0) as f32,
                height as f32,
            );
            snapshot.append_color(color, &bounds);
        }

        fn bars(&self, snapshot: &gtk::Snapshot, model: &BandModel) {
            let ink = gdk::RGBA::new(1.0, 1.0, 1.0, 0.92);
            let divider = gdk::RGBA::new(0.0, 0.0, 0.0, 0.45);
            for bar in &model.annotations.bars {
                let y = model.plot_height - (bar.lane + 1) as f64 * LANE_HEIGHT;
                if y < 0.0 {
                    continue;
                }
                let width = bar.x1 - bar.x0;
                Self::fill(
                    snapshot,
                    bar.x0,
                    y,
                    width,
                    LANE_HEIGHT - 1.0,
                    &kind_color(bar.kind, 0.42),
                );
                for x in &bar.dividers {
                    Self::fill(snapshot, *x, y, 1.0, LANE_HEIGHT - 1.0, &divider);
                }
                for (x, text) in &bar.texts {
                    self.text(snapshot, *x, y + 1.0, text, &ink);
                }
            }
        }

        fn labels(&self, snapshot: &gtk::Snapshot, model: &BandModel) {
            let strip_top = model.plot_height - model.annotations.strip_height();
            let ink = gdk::RGBA::new(1.0, 1.0, 1.0, 0.92);
            for (index, label) in model.annotations.labels.iter().enumerate() {
                let hovered = model.hover == Some(index);
                let kind = label.station.kind;
                let top = label.top();
                // A thin line from the name down to the bands.
                let tick_alpha = if hovered { 0.8 } else { 0.3 };
                Self::fill(
                    snapshot,
                    label.tick,
                    top,
                    1.0,
                    (strip_top - top).max(LABEL_HEIGHT),
                    &kind_color(kind, tick_alpha),
                );
                let back = if hovered { 0.9 } else { 0.6 };
                Self::fill(
                    snapshot,
                    label.left,
                    top,
                    label.width,
                    LABEL_HEIGHT,
                    &gdk::RGBA::new(0.05, 0.06, 0.08, back),
                );
                Self::fill(
                    snapshot,
                    label.left,
                    top,
                    label.width,
                    2.0,
                    &kind_color(kind, 0.95),
                );
                self.text(
                    snapshot,
                    label.left + LABEL_PAD,
                    top + 1.0,
                    &label.station.name,
                    &ink,
                );
            }
        }

        /// What is known of the place under the pointer.
        fn pointer(&self, snapshot: &gtk::Snapshot, model: &BandModel, width: f64, height: f64) {
            let Some((x, y)) = model.pointer else { return };
            if !model.here.is_empty() {
                // Under the frequency the scales show there.
                let (text_width, _) = self.size(&model.here);
                let text_x = if x > width - 130.0 {
                    x - 5.0 - text_width
                } else {
                    x + 6.0
                };
                self.text(
                    snapshot,
                    text_x.max(2.0),
                    31.0,
                    &model.here,
                    &gdk::RGBA::new(1.0, 0.9, 0.5, 0.85),
                );
            }

            let Some(label) = model
                .hover
                .and_then(|index| model.annotations.labels.get(index))
            else {
                return;
            };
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

            let sizes: Vec<(f64, f64)> = lines.iter().map(|line| self.size(line)).collect();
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
            Self::fill(
                snapshot,
                box_x - 1.0,
                box_y - 1.0,
                box_width + 2.0,
                box_height + 2.0,
                &kind_color(station.kind, 0.9),
            );
            Self::fill(
                snapshot,
                box_x,
                box_y,
                box_width,
                box_height,
                &gdk::RGBA::new(0.07, 0.08, 0.10, 0.96),
            );
            for (index, line) in lines.iter().enumerate() {
                let alpha = if index == 0 { 1.0 } else { 0.72 };
                self.text(
                    snapshot,
                    box_x + 8.0,
                    box_y + 6.0 + index as f64 * line_height,
                    line,
                    &gdk::RGBA::new(1.0, 1.0, 1.0, alpha),
                );
            }
        }
    }

    impl WidgetImpl for BandOverlay {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let model = self.model.borrow().clone();
            let widget = self.obj();
            let (width, height) = (widget.width() as f64, widget.height() as f64);
            self.labels(snapshot, &model);
            self.bars(snapshot, &model);
            self.pointer(snapshot, &model, width, height);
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
        if *imp.model.borrow() != model {
            imp.model.replace(model);
            self.queue_draw();
        }
    }

    /// The width a name takes when drawn here, in pixels.
    pub fn measure(&self, text: &str) -> f64 {
        self.imp().size(text).0
    }
}

impl Default for BandOverlay {
    fn default() -> Self {
        BandOverlay::new()
    }
}
