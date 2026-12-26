//! Hands the layers over the display what they are to show.

use super::*;
use crate::spectrum_view::press::Press;
use crate::spectrum_view::row_level::level_at;
use crate::spectrum_view::zone::Zone;

impl SpectrumView {
    /// The band a frequency is in, in words, with how it is likely to
    /// carry now where that is estimated: "40 m · CW · est. good".
    pub(super) fn describe(&self, freq_hz: f64) -> String {
        let plan = self.plan.borrow();
        let mut words = plan.describe(freq_hz);
        if let (Some(estimate), Some(band)) = (self.estimate.get(), plan.band_at(freq_hz))
            && matches!(band.kind, Kind::Amateur | Kind::Broadcast)
            && (1.5e6..30e6).contains(&freq_hz)
        {
            words.push_str(&format!(" · est. {}", estimate.rate(freq_hz).name()));
        }
        words
    }

    /// Works out where the band plan is drawn, for the view, the size, the
    /// plan and the time of day as they are now, and shows it.
    pub(in crate::spectrum_view) fn lay_out(&self) {
        let shown = self.shown.get();
        let annotations = match self.view.get() {
            Some(view) => annotations::lay_out(
                &self.plan.borrow(),
                view,
                UtcTime::now(),
                self.area.width() as f64,
                (shown.bands, shown.labels),
                annotations::label_rows(self.plot_height()),
                &mut |text| self.bands.measure(text),
            ),
            None => Annotations::default(),
        };
        if **self.annotations.borrow() != annotations {
            self.annotations.replace(Rc::new(annotations));
        }
        self.update_layers();
    }

    /// Hands the layers what they should show. Cheap to call: a layer is
    /// only recorded again if something on it changed.
    pub(super) fn update_layers(&self) {
        let (low, high) = self.display.get().spectrum_db();
        self.scales.set(Scales {
            view: self.view.get(),
            db_range: (low.round() as i32, high.round() as i32),
            plot_height: self.plot_height(),
        });
        self.bands.set(BandModel {
            annotations: self.annotations.borrow().clone(),
            plot_height: self.plot_height(),
        });
        self.update_time();
        self.update_channel();
        // What is under the pointer may be something else now.
        self.update_pointer();
    }

    /// Hands the time scale how fast the waterfall runs: a row of it is
    /// a device pixel high.
    pub(super) fn update_time(&self) {
        self.time.set(TimeScale {
            top: self.plot_height(),
            seconds_per_pixel: self.row_seconds.get() * self.area.scale_factor() as f64,
        });
    }

    /// Hands the channel's layer what it says of the selected channel:
    /// its frequency, and the edge that is being dragged.
    pub(in crate::spectrum_view) fn update_channel(&self) {
        let markers = self.markers.borrow();
        let (Some(view), Some(marker)) = (
            self.view.get(),
            markers.iter().find(|marker| marker.selected),
        ) else {
            self.channel.set(ChannelModel::default());
            return;
        };
        let width = self.width();
        let x_of = |freq_hz: f64| (view.x_of(freq_hz) * width).round();
        let edge = match *self.press.borrow() {
            Some(Press::Edge { edge, .. }) => {
                let edge_hz = match edge {
                    Edge::Low => marker.low_hz,
                    Edge::High => marker.high_hz,
                };
                Some((
                    x_of(edge_hz),
                    edge_note(edge_hz - marker.center_hz, marker.high_hz - marker.low_hz),
                ))
            }
            _ => None,
        };
        self.channel.set(ChannelModel {
            flag: Some((x_of(marker.center_hz), format_hz(marker.center_hz, 1.0))),
            edge,
        });
    }

    /// Hands the pointer's layer what is under the pointer. This is all
    /// that moving the pointer changes: the other layers stay as they
    /// were recorded.
    pub(super) fn update_pointer(&self) {
        let (Some((x, y)), Some(view)) = (self.pointer.get(), self.view.get()) else {
            self.pointer_layer.set(Pointer::default());
            return;
        };
        let width = self.width();
        let freq_hz = view.freq_at(x / width);
        let annotations = self.annotations.borrow();
        let label = match self.zone(x, y) {
            Zone::Label(index) => annotations.labels.get(index).cloned(),
            _ => None,
        };
        self.level_read.set(Some(Instant::now()));
        let level = level_at(&self.newest.borrow(), self.newest_range.get(), freq_hz)
            .map_or(String::new(), |db| format!("{db:.0} dBFS"));
        self.pointer_layer.set(Pointer {
            at: Some((x, y)),
            frequency: format_hz(freq_hz, view.span_hz / width),
            level,
            band: self.describe(freq_hz),
            label,
            strip_top: self.plot_height() - annotations.strip_height(),
        });
    }
}
