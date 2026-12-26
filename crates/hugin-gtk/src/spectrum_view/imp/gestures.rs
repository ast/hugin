//! What the pointer and the wheel do on the display.

use super::*;
use crate::spectrum_view::press::{Click, Press};
use crate::spectrum_view::zone::{Zone, zone_at};

/// Tuning step of Shift+scroll, in Hz.
const FINE_TUNE_HZ: f64 = 10.0;

/// Tuning step of Ctrl+scroll, in Hz.
const COARSE_TUNE_HZ: f64 = 1000.0;

/// A press that moves less than this many pixels is a click, not a drag.
const CLICK_SLOP: f64 = 4.0;

/// Change of the level range per scroll notch.
const RANGE_ZOOM: f32 = 1.1;

/// How much of the view's width a notch of sideways scrolling moves it.
const SCROLL_PAN: f64 = 0.04;

impl SpectrumView {
    /// Where the edges of the selected channel's passband are drawn, in
    /// widget coordinates.
    pub(super) fn passband_edges(&self) -> Option<(f64, f64)> {
        let view = self.view.get()?;
        let markers = self.markers.borrow();
        let selected = markers.iter().find(|marker| marker.selected)?;
        let x_of = |freq_hz: f64| view.x_of(freq_hz) * self.width();
        Some((x_of(selected.low_hz), x_of(selected.high_hz)))
    }

    pub(super) fn zone(&self, x: f64, y: f64) -> Zone {
        match zone_at(x, y, self.plot_height(), self.passband_edges()) {
            // A name lies on top of what only pans.
            zone @ (Zone::Band | Zone::Levels) => self
                .annotations
                .borrow()
                .label_at(x, y)
                .map_or(zone, Zone::Label),
            zone => zone,
        }
    }

    pub(super) fn pointer_moved(&self, pointer: Option<(f64, f64)>) {
        self.pointer.set(pointer);
        self.update_pointer();
        self.show_cursor();
    }

    /// The pointer shows what a drag would do where it is, and what the
    /// drag in progress does.
    pub(super) fn show_cursor(&self) {
        let cursor = match *self.press.borrow() {
            Some(Press::Split { .. }) => Some("row-resize"),
            Some(Press::Edge { .. }) => Some("ew-resize"),
            Some(Press::Levels { .. }) => Some("ns-resize"),
            Some(Press::Pan { moved: true, .. }) => Some("grabbing"),
            _ => self.pointer.get().and_then(|(x, y)| match self.zone(x, y) {
                Zone::Split => Some("row-resize"),
                Zone::Edge(_) => Some("ew-resize"),
                Zone::Levels => Some("ns-resize"),
                Zone::Label(_) => Some("pointer"),
                Zone::Band => None,
            }),
        };
        self.obj().set_cursor_from_name(cursor);
    }

    /// A second click: on the strip of bands, shows that band whole.
    pub(super) fn double_click(&self, x: f64, y: f64) {
        let Some(view) = self.view.get() else { return };
        let plot_height = self.plot_height();
        let strip_top = plot_height - self.annotations.borrow().strip_height();
        if self.zone(x, y) == Zone::Band && (strip_top..plot_height).contains(&y) {
            self.emit(ViewAction::Band(view.freq_at(x / self.width())));
        }
    }

    pub(super) fn scroll(&self, modifiers: gdk::ModifierType, dx: f64, dy: f64) {
        let step = if modifiers.contains(gdk::ModifierType::CONTROL_MASK) {
            Some(COARSE_TUNE_HZ)
        } else if modifiers.contains(gdk::ModifierType::SHIFT_MASK) {
            Some(FINE_TUNE_HZ)
        } else {
            None
        };
        if let Some(step_hz) = step {
            // Some systems turn Shift+wheel into sideways scrolling.
            let pending = self.tune_scroll.get() + if dy != 0.0 { dy } else { dx };
            let notches = pending.trunc();
            self.tune_scroll.set(pending - notches);
            if notches != 0.0 {
                // Scrolling up gives negative deltas and raises the frequency.
                self.emit(ViewAction::TuneSteps {
                    steps: -notches as i32,
                    step_hz,
                });
            }
            return;
        }
        let pointer = self.pointer.get();
        let plot_height = self.plot_height();
        if let Some((x, y)) = pointer
            && self.zone(x, y) == Zone::Levels
        {
            let from_top = (y / plot_height.max(1.0)) as f32;
            self.change_display(
                self.display
                    .get()
                    .zoomed(RANGE_ZOOM.powf(dy as f32), from_top),
            );
        } else if let Some(mut view) = self.view.get() {
            // Sideways moves the view, up and down zooms about the pointer.
            if dx.abs() > dy.abs() {
                view.pan(-dx * SCROLL_PAN);
            } else {
                let x = pointer.map_or(0.5, |(x, _)| x / self.width());
                view.zoom(x, 1.25f64.powf(dy), self.max_span());
            }
            self.set_view(view);
        }
    }

    /// Asks for the menu at a spot, which is "here" while it is up.
    pub(super) fn menu_at(&self, x: f64, y: f64) {
        let Some(view) = self.view.get() else { return };
        let width = self.width();
        self.anchor.set(Some(x / width));
        self.area.grab_focus();
        self.emit(ViewAction::Menu {
            x,
            y,
            freq_hz: view.pointed_at(x, width),
        });
    }

    pub(in crate::spectrum_view) fn open_menu(&self) {
        let (x, y) = self
            .pointer
            .get()
            .unwrap_or((self.width() / 2.0, self.plot_height() / 2.0));
        self.menu_at(x, y);
    }

    /// The place "here" means, as a share of the width: where the menu was
    /// opened while it is open, else under the pointer.
    pub(super) fn here(&self) -> Option<f64> {
        self.anchor
            .get()
            .or_else(|| self.pointer.get().map(|(x, _)| x / self.width()))
    }

    pub(in crate::spectrum_view) fn here_hz(&self) -> Option<f64> {
        let view = self.view.get()?;
        let width = self.width();
        Some(view.pointed_at(self.here()? * width, width))
    }

    pub(super) fn pan_press(&self, click: Click) -> Option<Press> {
        self.view.get().map(|view| Press::Pan {
            view,
            moved: false,
            click,
        })
    }

    pub(super) fn drag_begin(&self, x: f64, y: f64) {
        self.area.grab_focus();
        let press = match self.zone(x, y) {
            Zone::Split => Some(Press::Split { y }),
            Zone::Edge(edge) => Some(Press::Edge { edge, x }),
            Zone::Levels => Some(Press::Levels {
                display: self.display.get(),
            }),
            Zone::Label(index) => self.pan_press(
                self.annotations
                    .borrow()
                    .labels
                    .get(index)
                    .map_or(Click::Place(x), |label| {
                        Click::Station(label.station.clone())
                    }),
            ),
            Zone::Band => self.pan_press(Click::Place(x)),
        };
        self.press.replace(press);
        self.update_channel();
    }

    pub(super) fn drag_update(&self, dx: f64, dy: f64) {
        let press = self.press.borrow().clone();
        match press {
            Some(Press::Split { y }) => {
                let height = self.area.height().max(1) as f64;
                let mut display = self.display.get();
                display.split = (y + dy) / height;
                self.change_display(display.normalized());
            }
            // The scale follows the pointer: dragging down brings stronger
            // levels into the plot.
            Some(Press::Levels { display }) => {
                let per_pixel = display.spectrum_range_db / self.plot_height().max(1.0) as f32;
                self.change_display(display.shifted(dy as f32 * per_pixel));
            }
            Some(Press::Edge { edge, x }) => {
                if let Some(view) = self.view.get() {
                    let freq_hz = view.freq_at((x + dx) / self.width());
                    self.emit(ViewAction::PassbandEdge { edge, freq_hz });
                }
            }
            Some(Press::Pan {
                mut view, click, ..
            }) => {
                if dx.abs() < CLICK_SLOP && dy.abs() < CLICK_SLOP {
                    return;
                }
                // From here on the display is held and moved.
                self.press.replace(Some(Press::Pan {
                    view,
                    moved: true,
                    click,
                }));
                self.show_cursor();
                view.pan(dx / self.width());
                self.set_view(view);
            }
            None => {}
        }
    }

    pub(super) fn drag_end(&self, dx: f64, dy: f64) {
        // A press without movement is a click, which tunes: to the place,
        // or to what the name clicked on stands for.
        let press = self.press.take();
        self.show_cursor();
        self.update_channel();
        if dx.abs() >= CLICK_SLOP || dy.abs() >= CLICK_SLOP {
            return;
        }
        match press {
            Some(Press::Pan {
                view,
                click: Click::Place(x),
                ..
            }) => self.emit(ViewAction::Tune(view.pointed_at(x, self.width()))),
            Some(Press::Pan {
                click: Click::Station(station),
                ..
            }) => self.emit(ViewAction::Station {
                freq_hz: station.freq_hz,
                mode: station.mode,
            }),
            _ => {}
        }
    }
}
