//! The spectrum plot and waterfall: a widget that shows the rows the engine
//! sends, lets the user zoom, pan and tune with the pointer, and lets them
//! set the scales and the layout by dragging on the display itself.
//!
//! It knows nothing of the engine: what the user asks for is reported as
//! [`ViewAction`]s.

mod annotations;
mod band_overlay;
mod channel_overlay;
mod colormap;
mod decay;
mod edge;
mod gl_loader;
mod imp;
mod marker;
mod paint;
mod pointer_overlay;
mod press;
mod renderer;
mod row_level;
mod scales;
mod spectrum_request;
mod time_overlay;
mod view;
mod view_action;
mod zone;

pub use edge::Edge;
pub use marker::Marker;
pub use renderer::MAX_MARKERS;
pub use spectrum_request::SpectrumRequest;
pub use view_action::ViewAction;

use crate::annotation_settings::AnnotationSettings;
use crate::display_settings::DisplaySettings;
use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use hugin_bandplan::Plan;
use hugin_proto::SpectrumFrame;
use std::rc::Rc;

glib::wrapper! {
    pub struct SpectrumView(ObjectSubclass<imp::SpectrumView>)
        @extends gtk::Box, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

impl SpectrumView {
    pub fn new() -> SpectrumView {
        glib::Object::new()
    }

    /// Sets who is told what the user does on the display.
    pub fn on_action(&self, handler: impl Fn(ViewAction) + 'static) {
        *self.imp().on_action.borrow_mut() = Some(Rc::new(handler));
    }

    /// Sets what the first view shows instead of the receiver's whole band:
    /// a centre frequency and a width in Hz.
    pub fn set_start(&self, center_hz: Option<f64>, span_hz: Option<f64>) {
        self.imp().start.set((center_hz, span_hz));
    }

    /// Tells the display which band the receiver covers: its centre
    /// frequency and sample rate in Hz. The first band sets the view; after
    /// that the view moves with the band when the receiver is retuned.
    pub fn set_band(&self, band: Option<(f64, f64)>) {
        self.imp().set_band(band);
    }

    /// Shows a new spectrum row.
    pub fn push_row(&self, frame: &SpectrumFrame) {
        self.imp().push_row(frame);
    }

    /// Sets the channels marked on the display.
    pub fn set_markers(&self, markers: Vec<Marker>) {
        let imp = self.imp();
        if *imp.markers.borrow() != markers {
            *imp.markers.borrow_mut() = markers;
            imp.area.queue_render();
            imp.update_channel();
        }
    }

    /// Sets what is known about frequencies, for showing on the display.
    pub fn set_plan(&self, plan: Rc<Plan>) {
        self.imp().set_plan(plan);
    }

    /// Brings what is shown of the band plan up to the time of day:
    /// stations come on the air and leave it.
    pub fn refresh_plan(&self) {
        self.imp().lay_out();
    }

    /// Sets how the shortwave bands are likely to carry now, for telling
    /// under the pointer; `None` when that is not known.
    pub fn set_estimate(&self, estimate: Option<hugin_prop::Estimate>) {
        self.imp().set_estimate(estimate);
    }

    /// Sets what of the band plan is shown.
    pub fn set_annotations(&self, shown: AnnotationSettings) {
        self.imp().set_shown(shown);
    }

    /// The frequencies in view, from and to, in Hz.
    pub fn shown_hz(&self) -> Option<(f64, f64)> {
        let view = self.imp().view.get()?;
        Some((view.f_lo(), view.f_hi()))
    }

    /// The frequency "here" means, in Hz: where the menu was opened while
    /// it is open, else under the pointer, if it is over the display.
    pub fn here_hz(&self) -> Option<f64> {
        self.imp().here_hz()
    }

    /// Ends what `ViewAction::Menu` began: "here" is under the pointer
    /// again.
    pub fn menu_closed(&self) {
        self.imp().set_anchor(None);
    }

    /// Asks for the menu as the secondary button does, at the pointer, or
    /// in the middle of the plot if the pointer is elsewhere.
    pub fn open_menu(&self) {
        self.imp().open_menu();
    }

    /// Forgets the strongest levels kept for the peak-hold curve, which
    /// are then kept anew.
    pub fn clear_peak(&self) {
        self.imp().clear_peak();
    }

    /// Gives the display the keyboard.
    pub fn focus(&self) {
        self.imp().focus();
    }

    /// Multiplies the width of the view by `factor`; below one zooms in.
    pub fn zoom_by(&self, factor: f64) {
        self.imp().zoom_by(factor);
    }

    /// Moves the view by `share` of its width, up in frequency if positive.
    pub fn pan_by(&self, share: f64) {
        self.imp().pan_by(share);
    }

    /// Shows the receiver's whole band.
    pub fn show_all(&self) {
        self.imp().show_all();
    }

    /// Makes sure the frequency the channel was just tuned to can be
    /// seen: the view stays as it is if the frequency is in it, and is
    /// centred on it if not. `receiver_moved` says that the receiver is
    /// being moved for it, which the view then does not follow.
    pub fn show_tuned(&self, freq_hz: f64, receiver_moved: bool) {
        self.imp().show_tuned(freq_hz, receiver_moved);
    }

    /// Shows a range of frequencies with a little room at each side, or
    /// as much of it about its middle as the view can be zoomed out to.
    pub fn show_range(&self, lo_hz: f64, hi_hz: f64) {
        self.imp().show_range(lo_hz, hi_hz);
    }

    /// Brings `freq_hz` to the middle of the view.
    pub fn center_on(&self, freq_hz: f64) {
        self.imp().center_on(freq_hz);
    }

    pub fn display(&self) -> DisplaySettings {
        self.imp().display.get()
    }

    /// Sets the scales and the layout.
    pub fn set_display(&self, display: DisplaySettings) {
        self.imp().set_display(display);
    }

    /// `display` with its scales fitted to the newest row, if there is one.
    pub fn fitted(&self, display: DisplaySettings) -> Option<DisplaySettings> {
        display.fitted_to(&self.imp().newest.borrow())
    }

    /// The spectrum to ask the engine for: the frequencies in view with one
    /// bin per device pixel, but never more bins than the engine's FFT has
    /// across the view, where its bins are `bin_hz` apart. When zoomed in
    /// that far the trace is drawn through the real data points, not
    /// through copies of them.
    pub fn spectrum_request(&self, bin_hz: Option<f64>) -> Option<SpectrumRequest> {
        let imp = self.imp();
        let view = imp.view.get()?;
        let pixels = imp.area.width() * imp.area.scale_factor();
        if pixels <= 0 {
            return None;
        }
        let resolved = bin_hz.map_or(f64::MAX, |bin_hz| view.span_hz / bin_hz);
        let bins = (pixels as f64)
            .min(resolved.ceil())
            .clamp(16.0, renderer::TEX_WIDTH as f64);
        Some(SpectrumRequest {
            f_lo: view.f_lo(),
            f_hi: view.f_hi(),
            bins: bins as u16,
        })
    }
}

impl Default for SpectrumView {
    fn default() -> Self {
        SpectrumView::new()
    }
}
