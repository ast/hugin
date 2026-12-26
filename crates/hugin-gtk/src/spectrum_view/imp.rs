use super::annotations::{self, Annotations};
use super::band_overlay::{BandModel, BandOverlay};
use super::channel_overlay::{ChannelModel, ChannelOverlay, edge_note};
use super::edge::Edge;
use super::gl_loader::load_gl;
use super::marker::Marker;
use super::pointer_overlay::{Pointer, PointerOverlay};
use super::press::Press;
use super::renderer::Renderer;
use super::scales::{ScaleOverlay, Scales};
use super::time_overlay::{TimeOverlay, TimeScale};
use super::view::View;
use super::view_action::ViewAction;
use crate::annotation_settings::AnnotationSettings;
use crate::display_settings::DisplaySettings;
use crate::format::format_hz;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib, prelude::*};
use hugin_bandplan::{Kind, Plan, UtcTime};
use hugin_prop::Estimate;
use hugin_proto::SpectrumFrame;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

/// A frequency this near an edge of the view, as a share of its width, is
/// not in sight enough: the view is moved to it.
const IN_SIGHT: f64 = 0.04;

/// How much wider than a range the view is made to show it, so that its
/// ends are not at the very edges.
const ROOM: f64 = 1.1;

/// How long after the receiver was moved for a frequency the view keeps
/// from following it: until the engine has reported the move.
const HOLD: Duration = Duration::from_millis(1500);

/// How often the level under a pointer that stays where it is, is read
/// anew: often enough to follow a signal, seldom enough to be read.
const LEVEL_EVERY: Duration = Duration::from_millis(250);

/// Widest view when no receiver is open, in Hz.
const DEFAULT_MAX_SPAN_HZ: f64 = 10e6;

mod gestures;
mod layers;

/// Who is told what the user does on the display.
type ActionHandler = Rc<dyn Fn(ViewAction)>;

#[derive(Default)]
pub struct SpectrumView {
    pub(super) area: gtk::GLArea,
    // The layers over the GL display, bottom to top. Each is recorded
    // again only when what it shows changes.
    scales: ScaleOverlay,
    time: TimeOverlay,
    bands: BandOverlay,
    channel: ChannelOverlay,
    pointer_layer: PointerOverlay,
    /// What is known about frequencies.
    plan: RefCell<Rc<Plan>>,
    /// What of it is shown.
    shown: Cell<AnnotationSettings>,
    /// How the shortwave bands are likely to carry now, if that is known.
    estimate: Cell<Option<Estimate>>,
    /// Where it is drawn, for the view as it is now.
    annotations: RefCell<Rc<Annotations>>,
    renderer: RefCell<Option<Renderer>>,
    pub(super) view: Cell<Option<View>>,
    /// Centre frequency and sample rate of the receiver, in Hz.
    band: Cell<Option<(f64, f64)>>,
    /// Until when the view stays where it is though the receiver moves:
    /// set when the receiver is moved for a frequency the view already
    /// shows.
    held_until: Cell<Option<Instant>>,
    /// Centre and width asked for the first view.
    pub(super) start: Cell<(Option<f64>, Option<f64>)>,
    pub(super) display: Cell<DisplaySettings>,
    pub(super) markers: RefCell<Vec<Marker>>,
    /// The levels of the newest row.
    pub(super) newest: RefCell<Vec<u8>>,
    /// The frequencies the newest row covers, from and to, in Hz.
    newest_range: Cell<(f64, f64)>,
    /// How much signal a row of the waterfall is, in seconds; zero
    /// before the first row.
    row_seconds: Cell<f64>,
    /// When the level under the pointer was last read.
    level_read: Cell<Option<Instant>>,
    /// Pointer position in widget coordinates, if over the display.
    pointer: Cell<Option<(f64, f64)>>,
    press: RefCell<Option<Press>>,
    /// Where a menu was opened, as a share of the width: "here" to what
    /// the menu offers, while it is open.
    anchor: Cell<Option<f64>>,
    /// Scrolling not yet turned into tuning steps; touchpads scroll in
    /// fractions of a notch.
    tune_scroll: Cell<f64>,
    pub(super) on_action: RefCell<Option<ActionHandler>>,
}

#[glib::object_subclass]
impl ObjectSubclass for SpectrumView {
    const NAME: &'static str = "HuginSpectrumView";
    type Type = super::SpectrumView;
    type ParentType = gtk::Box;
}

impl ObjectImpl for SpectrumView {
    fn constructed(&self) {
        self.parent_constructed();
        let obj = self.obj();

        self.area
            .set_allowed_apis(gdk::GLAPI::GL | gdk::GLAPI::GLES);
        self.area.set_hexpand(true);
        self.area.set_vexpand(true);
        // The overlays only draw; the pointer belongs to this widget.
        self.scales.set_can_target(false);
        self.time.set_can_target(false);
        self.bands.set_can_target(false);
        self.channel.set_can_target(false);
        self.pointer_layer.set_can_target(false);
        let stack = gtk::Overlay::new();
        stack.set_child(Some(&self.area));
        stack.add_overlay(&self.scales);
        stack.add_overlay(&self.time);
        stack.add_overlay(&self.bands);
        stack.add_overlay(&self.channel);
        stack.add_overlay(&self.pointer_layer);
        obj.append(&stack);

        self.area.connect_realize(glib::clone!(
            #[weak]
            obj,
            move |_| obj.imp().realize()
        ));
        self.area.connect_unrealize(glib::clone!(
            #[weak]
            obj,
            move |area| {
                area.make_current();
                if let Some(renderer) = obj.imp().renderer.borrow_mut().take() {
                    renderer.destroy();
                }
            }
        ));
        self.area.connect_render(glib::clone!(
            #[weak]
            obj,
            #[upgrade_or]
            glib::Propagation::Stop,
            move |_, _| {
                obj.imp().render();
                glib::Propagation::Stop
            }
        ));
        self.area.connect_resize(glib::clone!(
            #[weak]
            obj,
            move |_, _, _| {
                let imp = obj.imp();
                imp.lay_out();
                imp.emit(ViewAction::ViewChanged);
            }
        ));

        // Scroll zooms around the pointer: in frequency, or over the level
        // labels in level. With Shift it tunes the channel in fine steps,
        // with Ctrl in coarse ones; wheel up is up in frequency.
        let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::BOTH_AXES);
        scroll.connect_scroll(glib::clone!(
            #[weak]
            obj,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |scroll, dx, dy| {
                obj.imp().scroll(scroll.current_event_state(), dx, dy);
                glib::Propagation::Stop
            }
        ));
        obj.add_controller(scroll);

        let drag = gtk::GestureDrag::new();
        drag.connect_drag_begin(glib::clone!(
            #[weak]
            obj,
            move |_, x, y| obj.imp().drag_begin(x, y)
        ));
        drag.connect_drag_update(glib::clone!(
            #[weak]
            obj,
            move |_, dx, dy| obj.imp().drag_update(dx, dy)
        ));
        drag.connect_drag_end(glib::clone!(
            #[weak]
            obj,
            move |_, dx, dy| obj.imp().drag_end(dx, dy)
        ));
        obj.add_controller(drag);

        // The secondary button asks for a menu at that spot.
        let menu = gtk::GestureClick::new();
        menu.set_button(gdk::BUTTON_SECONDARY);
        menu.connect_pressed(glib::clone!(
            #[weak]
            obj,
            move |gesture, _, x, y| {
                gesture.set_state(gtk::EventSequenceState::Claimed);
                obj.imp().menu_at(x, y);
            }
        ));
        obj.add_controller(menu);

        // A second click on the strip of bands shows the band whole.
        let click = gtk::GestureClick::new();
        click.set_button(gdk::BUTTON_PRIMARY);
        click.connect_pressed(glib::clone!(
            #[weak]
            obj,
            move |_, presses, x, y| {
                if presses == 2 {
                    obj.imp().double_click(x, y);
                }
            }
        ));
        obj.add_controller(click);

        // Keys bound to the display act while it has the keyboard, which a
        // click gives it; a thin frame shows when that is so.
        self.area.set_focusable(true);
        self.area.add_css_class("display");

        let motion = gtk::EventControllerMotion::new();
        motion.connect_motion(glib::clone!(
            #[weak]
            obj,
            move |_, x, y| obj.imp().pointer_moved(Some((x, y)))
        ));
        motion.connect_leave(glib::clone!(
            #[weak]
            obj,
            move |_| obj.imp().pointer_moved(None)
        ));
        obj.add_controller(motion);
    }
}

impl WidgetImpl for SpectrumView {}
impl BoxImpl for SpectrumView {}

impl SpectrumView {
    fn emit(&self, action: ViewAction) {
        let handler = self.on_action.borrow().clone();
        if let Some(handler) = handler {
            handler(action);
        }
    }

    fn width(&self) -> f64 {
        self.area.width().max(1) as f64
    }

    /// Height of the spectrum plot in widget coordinates. The one place
    /// that turns the split into pixels.
    fn plot_height(&self) -> f64 {
        (self.area.height() as f64 * self.display.get().split).floor()
    }

    pub(super) fn set_estimate(&self, estimate: Option<Estimate>) {
        if self.estimate.replace(estimate) != estimate {
            self.update_pointer();
        }
    }

    pub(super) fn set_plan(&self, plan: Rc<Plan>) {
        self.plan.replace(plan);
        self.lay_out();
    }

    pub(super) fn set_shown(&self, shown: AnnotationSettings) {
        if self.shown.replace(shown) != shown {
            self.lay_out();
        }
    }

    /// Widest span the view may be zoomed out to.
    fn max_span(&self) -> f64 {
        self.band
            .get()
            .map_or(DEFAULT_MAX_SPAN_HZ, |(_, rate)| rate * 2.0)
    }

    fn set_view(&self, view: View) {
        self.view.set(Some(view));
        self.area.queue_render();
        self.lay_out();
        self.emit(ViewAction::ViewChanged);
    }

    pub(super) fn set_band(&self, band: Option<(f64, f64)>) {
        let previous = self.band.replace(band);
        let Some((center, rate)) = band else { return };
        match self.view.get() {
            // The first view: the receiver's whole band, or what was asked
            // for.
            None => {
                let (start_center, start_span) = self.start.get();
                let mut view = View::new(start_center.unwrap_or(center), rate);
                if let Some(span) = start_span.filter(|span| *span > 0.0) {
                    view.zoom(0.5, span / rate, rate * 2.0);
                }
                self.set_view(view);
            }
            // Retuned, by this window or by anyone else: move the view by
            // as much as the band moved, keeping the zoom. Not when the
            // receiver was moved for a frequency the view was set to show.
            Some(mut view) => {
                let held = self
                    .held_until
                    .get()
                    .is_some_and(|until| Instant::now() < until);
                if let Some((previous, _)) = previous
                    && previous != center
                    && !held
                {
                    view.center_hz += center - previous;
                    self.set_view(view);
                }
            }
        }
    }

    pub(super) fn set_display(&self, display: DisplaySettings) {
        let display = display.normalized();
        let was = self.display.replace(display);
        if was == display {
            return;
        }
        if let Some(renderer) = self.renderer.borrow_mut().as_mut() {
            renderer.set_decay(display.decay());
            renderer.set_peak_hold(display.peak_hold);
            if was.palette != display.palette {
                self.area.make_current();
                if self.area.error().is_none() {
                    renderer.set_palette(display.palette);
                }
            }
        }
        self.area.queue_render();
        // The split decides how many rows of names there is room for;
        // nothing else here moves the band plan.
        if was.split != display.split {
            self.lay_out();
        } else {
            self.update_layers();
        }
    }

    /// A change of scale or layout made on the display itself.
    fn change_display(&self, display: DisplaySettings) {
        if display != self.display.get() {
            self.set_display(display);
            self.emit(ViewAction::Display(self.display.get()));
        }
    }

    pub(super) fn push_row(&self, frame: &SpectrumFrame) {
        self.area.make_current();
        if self.area.error().is_some() {
            return;
        }
        if let Some(renderer) = self.renderer.borrow_mut().as_mut() {
            renderer.push_row(frame);
            self.area.queue_render();
            {
                let mut newest = self.newest.borrow_mut();
                newest.clear();
                newest.extend_from_slice(frame.trace(0));
            }
            self.newest_range.set((frame.f_lo, frame.f_hi));
            // The waterfall's speed is that of its rows.
            if self.row_seconds.replace(frame.dur_us as f64 * 1e-6) != frame.dur_us as f64 * 1e-6 {
                self.update_time();
            }
            // The level under a pointer that is not moved is read anew
            // now and then, not with every row.
            if self.pointer.get().is_some()
                && self
                    .level_read
                    .get()
                    .is_none_or(|read| read.elapsed() >= LEVEL_EVERY)
            {
                self.update_pointer();
            }
        }
    }

    fn realize(&self) {
        self.area.make_current();
        if let Some(error) = self.area.error() {
            self.emit(ViewAction::Fault(format!(
                "OpenGL is not available: {error}"
            )));
            return;
        }
        match load_gl().and_then(Renderer::new) {
            Ok(mut renderer) => {
                let display = self.display.get();
                renderer.set_decay(display.decay());
                renderer.set_peak_hold(display.peak_hold);
                renderer.set_palette(display.palette);
                *self.renderer.borrow_mut() = Some(renderer);
            }
            Err(reason) => self.emit(ViewAction::Fault(format!(
                "Could not set up OpenGL drawing: {reason}"
            ))),
        }
    }

    fn render(&self) {
        let scale = self.area.scale_factor();
        let (width, height) = (self.area.width() * scale, self.area.height() * scale);
        if let Some(renderer) = self.renderer.borrow_mut().as_mut() {
            let display = self.display.get();
            renderer.draw(
                self.view.get().unwrap_or(View::new(0.0, 1.0)),
                (width, height),
                (self.plot_height() * scale as f64) as f32,
                scale as f32,
                &display,
                &self.markers.borrow(),
            );
        }
    }

    pub(super) fn set_anchor(&self, anchor: Option<f64>) {
        self.anchor.set(anchor);
    }

    /// Forgets the strongest levels kept for the second curve.
    pub(super) fn clear_peak(&self) {
        if let Some(renderer) = self.renderer.borrow_mut().as_mut() {
            renderer.clear_peak();
            self.area.queue_render();
        }
    }

    pub(super) fn focus(&self) {
        self.area.grab_focus();
    }

    /// Multiplies the width of the view by `factor`, about "here", or about
    /// the middle if the pointer is elsewhere.
    pub(super) fn zoom_by(&self, factor: f64) {
        if let Some(mut view) = self.view.get() {
            view.zoom(self.here().unwrap_or(0.5), factor, self.max_span());
            self.set_view(view);
        }
    }

    /// Moves the view by `share` of its width, up in frequency if positive.
    pub(super) fn pan_by(&self, share: f64) {
        if let Some(mut view) = self.view.get() {
            view.pan(-share);
            self.set_view(view);
        }
    }

    /// Shows the receiver's whole band.
    pub(super) fn show_all(&self) {
        if let Some((center, rate)) = self.band.get() {
            self.set_view(View::new(center, rate));
        }
    }

    /// Shows a range of frequencies with a little room at each side, or
    /// as much of it about its middle as the view can be zoomed out to.
    pub(super) fn show_range(&self, lo_hz: f64, hi_hz: f64) {
        if self.view.get().is_none() || hi_hz <= lo_hz {
            return;
        }
        let span = ((hi_hz - lo_hz) * ROOM).clamp(View::MIN_SPAN_HZ, self.max_span());
        self.set_view(View::new((lo_hz + hi_hz) / 2.0, span));
    }

    /// Makes sure a frequency just tuned to can be seen: centres the view
    /// on it, keeping the zoom, unless it is in view already and clear of
    /// the edges. If the receiver is being moved for it, the view stays
    /// on the frequency and does not follow the receiver.
    pub(super) fn show_tuned(&self, freq_hz: f64, receiver_moved: bool) {
        if receiver_moved {
            self.held_until.set(Some(Instant::now() + HOLD));
        }
        if let Some(mut view) = self.view.get() {
            let x = view.x_of(freq_hz);
            if !(IN_SIGHT..=1.0 - IN_SIGHT).contains(&x) {
                view.center_hz = freq_hz;
                self.set_view(view);
            }
        }
    }

    /// Brings `freq_hz` to the middle of the view, keeping the zoom.
    pub(super) fn center_on(&self, freq_hz: f64) {
        if let Some(mut view) = self.view.get() {
            view.center_hz = freq_hz;
            self.set_view(view);
        }
    }
}
