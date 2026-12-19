//! What the layers drawn over the GL display share: text that is shaped
//! once and kept, and plain rectangles.
//!
//! The layers emit GTK render nodes instead of painting with Cairo: lines
//! and boxes are colour rectangles and text is glyphs from GTK's texture
//! atlas, all drawn by GTK's renderer on the GPU. Nothing is rasterised
//! on the CPU, and a layer's nodes are only recorded again when what it
//! shows changes.

use gtk::prelude::*;
use gtk::{gdk, graphene, gsk, pango};
use std::cell::RefCell;
use std::collections::HashMap;

/// Text on the display is this much smaller than in the controls.
const TEXT_SCALE: f64 = 0.82;

/// Text layouts kept before the cache is emptied.
const MAX_CACHED_LAYOUTS: usize = 512;

/// Shaped text by content: what a layer says repeats from one recording
/// to the next.
#[derive(Default)]
pub struct TextCache {
    layouts: RefCell<HashMap<String, pango::Layout>>,
}

impl TextCache {
    fn layout(&self, widget: &impl IsA<gtk::Widget>, text: &str) -> pango::Layout {
        let mut layouts = self.layouts.borrow_mut();
        if layouts.len() > MAX_CACHED_LAYOUTS {
            layouts.clear();
        }
        layouts
            .entry(text.to_string())
            .or_insert_with(|| {
                let layout = widget.create_pango_layout(Some(text));
                let attributes = pango::AttrList::new();
                attributes.insert(pango::AttrFloat::new_scale(TEXT_SCALE));
                // Digits of equal width: a number that changes keeps its place.
                attributes.insert(pango::AttrFontFeatures::new("tnum=1"));
                layout.set_attributes(Some(&attributes));
                layout
            })
            .clone()
    }

    /// Width and height of a text as drawn on `widget`, in pixels.
    pub fn size(&self, widget: &impl IsA<gtk::Widget>, text: &str) -> (f64, f64) {
        let (width, height) = self.layout(widget, text).pixel_size();
        (width as f64, height as f64)
    }

    /// Draws a text with its top left corner at a place.
    pub fn draw(
        &self,
        widget: &impl IsA<gtk::Widget>,
        snapshot: &gtk::Snapshot,
        (x, y): (f64, f64),
        text: &str,
        color: &gdk::RGBA,
    ) {
        let layout = self.layout(widget, text);
        snapshot.save();
        snapshot.translate(&graphene::Point::new(x.round() as f32, y.round() as f32));
        snapshot.append_layout(&layout, color);
        snapshot.restore();
    }
}

/// Draws a rectangle of one colour, at least a pixel wide: a line, a
/// bar, a background. Its edges are on whole pixels, so that it is as
/// sharp as it is meant.
pub fn fill(snapshot: &gtk::Snapshot, x: f64, y: f64, width: f64, height: f64, color: &gdk::RGBA) {
    let (left, top) = (x.round(), y.round());
    let bounds = graphene::Rect::new(
        left as f32,
        top as f32,
        ((x + width).round() - left).max(1.0) as f32,
        ((y + height).round() - top).max(1.0) as f32,
    );
    snapshot.append_color(color, &bounds);
}

/// Draws a rectangle of one colour with rounded corners: what text
/// stands on.
pub fn fill_rounded(
    snapshot: &gtk::Snapshot,
    (x, y): (f64, f64),
    (width, height): (f64, f64),
    radius: f32,
    color: &gdk::RGBA,
) {
    let bounds = graphene::Rect::new(
        x.round() as f32,
        y.round() as f32,
        width.round() as f32,
        height.round() as f32,
    );
    snapshot.push_rounded_clip(&gsk::RoundedRect::from_rect(bounds, radius));
    snapshot.append_color(color, &bounds);
    snapshot.pop();
}

/// Where a note beside the pointer's line begins: to its right, or to its
/// left when that would run off a display `width` wide.
pub fn beside(x: f64, text_width: f64, width: f64) -> f64 {
    if x + 6.0 + text_width > width - 2.0 {
        (x - 5.0 - text_width).max(2.0)
    } else {
        x + 6.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_stays_on_the_display() {
        assert_eq!(beside(100.0, 80.0, 1000.0), 106.0);
        assert_eq!(beside(950.0, 80.0, 1000.0), 865.0);
        assert_eq!(beside(40.0, 990.0, 1000.0), 2.0);
    }
}
