use super::annotations::{self, Annotations};
use super::band_overlay::{BandModel, BandOverlay};
use super::channel_overlay::{ChannelModel, ChannelOverlay, edge_note};
use super::edge::Edge;
use super::gl_loader::load_gl;
use super::marker::Marker;
use super::pointer_overlay::{Pointer, PointerOverlay};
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

/// Tuning step of Shift+scroll, in Hz.
const FINE_TUNE_HZ: f64 = 10.0;

/// Tuning step of Ctrl+scroll, in Hz.
const COARSE_TUNE_HZ: f64 = 1000.0;

/// A press that moves less than this many pixels is a click, not a drag.
const CLICK_SLOP: f64 = 4.0;

/// Width of the strip at the left of the plot, holding the level labels,
/// where dragging and scrolling change the level scale.
const LEVEL_STRIP: f64 = 72.0;

/// How near the pointer must be to the line between plot and waterfall to
/// take hold of it, in pixels.
const SPLIT_GRIP: f64 = 5.0;

/// How near the pointer must be to an edge of the passband to take hold of
/// it, in pixels.
const EDGE_GRIP: f64 = 4.0;

/// Change of the level range per scroll notch.
const RANGE_ZOOM: f32 = 1.1;

/// A frequency this near an edge of the view, as a share of its width, is
/// not in sight enough: the view is moved to it.
const IN_SIGHT: f64 = 0.04;

/// How much wider than a range the view is made to show it, so that its
/// ends are not at the very edges.
const ROOM: f64 = 1.1;

/// How long after the receiver was moved for a frequency the view keeps
/// from following it: until the engine has reported the move.
const HOLD: Duration = Duration::from_millis(1500);

/// How much of the view's width a notch of sideways scrolling moves it.
const SCROLL_PAN: f64 = 0.04;

/// How often the level under a pointer that stays where it is, is read
/// anew: often enough to follow a signal, seldom enough to be read.
const LEVEL_EVERY: Duration = Duration::from_millis(250);

/// Widest view when no receiver is open, in Hz.
const DEFAULT_MAX_SPAN_HZ: f64 = 10e6;

/// Who is told what the user does on the display.
type ActionHandler = Rc<dyn Fn(ViewAction)>;

/// The part of the display under the pointer, by what dragging there does.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Zone {
    /// The line between plot and waterfall: moves it.
    Split,
    /// An edge of the selected channel's passband: moves it.
    Edge(Edge),
    /// The level labels: moves the level scale.
    Levels,
    /// The name of a known frequency: a click tunes to it.
    Label(usize),
    /// Anywhere else: pans in frequency, and a click tunes.
    Band,
}

/// What the press in progress began as.
#[derive(Debug, Clone, Copy)]
enum Press {
    Split {
        y: f64,
    },
    Levels {
        display: DisplaySettings,
    },
    Edge {
        edge: Edge,
        x: f64,
    },
    Band {
        view: View,
        x: f64,
        /// Whether it has become a drag, which pans.
        moved: bool,
    },
    /// On the label of this number; dragging from it still pans.
    Label {
        view: View,
        index: usize,
        moved: bool,
    },
}

/// The zone at a pointer position, given the height of the plot and where
/// the edges of the selected channel's passband are drawn, if it has one.
pub(super) fn zone_at(x: f64, y: f64, plot_height: f64, edges: Option<(f64, f64)>) -> Zone {
    // The nearer edge, if within reach; the passband is only drawn on the
    // plot.
    let edge = edges.filter(|_| y < plot_height).and_then(|(low, high)| {
        let (edge, distance) = if (x - low).abs() <= (x - high).abs() {
            (Edge::Low, (x - low).abs())
        } else {
            (Edge::High, (x - high).abs())
        };
        (distance <= EDGE_GRIP).then_some(edge)
    });
    if (y - plot_height).abs() <= SPLIT_GRIP {
        Zone::Split
    } else if let Some(edge) = edge {
        Zone::Edge(edge)
    } else if x < LEVEL_STRIP && y < plot_height {
        Zone::Levels
    } else {
        Zone::Band
    }
}

/// The level at a frequency in a row of `levels` that covers `range`
/// in Hz, in dBFS; `None` where the row has nothing.
pub(super) fn level_at(levels: &[u8], (f_lo, f_hi): (f64, f64), freq_hz: f64) -> Option<f32> {
    if levels.is_empty() || !(f_lo..f_hi).contains(&freq_hz) {
        return None;
    }
    let bin = ((freq_hz - f_lo) / (f_hi - f_lo) * levels.len() as f64) as usize;
    let level = *levels.get(bin)?;
    (level != SpectrumFrame::NO_DATA)
        .then_some(SpectrumFrame::DB_FLOOR + (level as f32 - 1.0) * SpectrumFrame::DB_STEP)
}

/// The frequency a pointer at `x` of `width` pixels points at: rounded to
/// the finest step a pixel can tell apart, so that pointing at a signal
/// gives a round number.
pub(super) fn pointed_at(view: View, x: f64, width: f64) -> f64 {
    let step = 10f64
        .powf((view.span_hz / width).log10().floor())
        .clamp(1.0, 1000.0);
    (view.freq_at(x / width) / step).round() * step
}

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
    press: Cell<Option<Press>>,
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

    /// Where the edges of the selected channel's passband are drawn, in
    /// widget coordinates.
    fn passband_edges(&self) -> Option<(f64, f64)> {
        let view = self.view.get()?;
        let markers = self.markers.borrow();
        let selected = markers.iter().find(|marker| marker.selected)?;
        let x_of = |freq_hz: f64| view.x_of(freq_hz) * self.width();
        Some((x_of(selected.low_hz), x_of(selected.high_hz)))
    }

    fn zone(&self, x: f64, y: f64) -> Zone {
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

    /// The band a frequency is in, in words, with how it is likely to
    /// carry now where that is estimated: "40 m · CW · est. good".
    fn describe(&self, freq_hz: f64) -> String {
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

    /// Works out where the band plan is drawn, for the view, the size, the
    /// plan and the time of day as they are now, and shows it.
    pub(super) fn lay_out(&self) {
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
        self.update_scales();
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
        // The split decides how many rows of names there is room for.
        self.lay_out();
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

    /// Hands the layers what they should show. Cheap to call: a layer is
    /// only recorded again if something on it changed.
    fn update_scales(&self) {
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
    fn update_time(&self) {
        self.time.set(TimeScale {
            top: self.plot_height(),
            seconds_per_pixel: self.row_seconds.get() * self.area.scale_factor() as f64,
        });
    }

    /// Hands the channel's layer what it says of the selected channel:
    /// its frequency, and the edge that is being dragged.
    pub(super) fn update_channel(&self) {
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
        let edge = match self.press.get() {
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
    fn update_pointer(&self) {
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

    fn pointer_moved(&self, pointer: Option<(f64, f64)>) {
        self.pointer.set(pointer);
        self.update_pointer();
        self.show_cursor();
    }

    /// The pointer shows what a drag would do where it is, and what the
    /// drag in progress does.
    fn show_cursor(&self) {
        let cursor = match self.press.get() {
            Some(Press::Split { .. }) => Some("row-resize"),
            Some(Press::Edge { .. }) => Some("ew-resize"),
            Some(Press::Levels { .. }) => Some("ns-resize"),
            Some(Press::Band { moved: true, .. } | Press::Label { moved: true, .. }) => {
                Some("grabbing")
            }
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
    fn double_click(&self, x: f64, y: f64) {
        let Some(view) = self.view.get() else { return };
        let plot_height = self.plot_height();
        let strip_top = plot_height - self.annotations.borrow().strip_height();
        if self.zone(x, y) == Zone::Band && (strip_top..plot_height).contains(&y) {
            self.emit(ViewAction::Band(view.freq_at(x / self.width())));
        }
    }

    fn scroll(&self, modifiers: gdk::ModifierType, dx: f64, dy: f64) {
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
    fn menu_at(&self, x: f64, y: f64) {
        let Some(view) = self.view.get() else { return };
        let width = self.width();
        self.anchor.set(Some(x / width));
        self.area.grab_focus();
        self.emit(ViewAction::Menu {
            x,
            y,
            freq_hz: pointed_at(view, x, width),
        });
    }

    pub(super) fn open_menu(&self) {
        let (x, y) = self
            .pointer
            .get()
            .unwrap_or((self.width() / 2.0, self.plot_height() / 2.0));
        self.menu_at(x, y);
    }

    /// The place "here" means, as a share of the width: where the menu was
    /// opened while it is open, else under the pointer.
    fn here(&self) -> Option<f64> {
        self.anchor
            .get()
            .or_else(|| self.pointer.get().map(|(x, _)| x / self.width()))
    }

    pub(super) fn here_hz(&self) -> Option<f64> {
        let view = self.view.get()?;
        let width = self.width();
        Some(pointed_at(view, self.here()? * width, width))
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

    fn drag_begin(&self, x: f64, y: f64) {
        self.area.grab_focus();
        let press = match self.zone(x, y) {
            Zone::Split => Some(Press::Split { y }),
            Zone::Edge(edge) => Some(Press::Edge { edge, x }),
            Zone::Levels => Some(Press::Levels {
                display: self.display.get(),
            }),
            Zone::Label(index) => self.view.get().map(|view| Press::Label {
                view,
                index,
                moved: false,
            }),
            Zone::Band => self.view.get().map(|view| Press::Band {
                view,
                x,
                moved: false,
            }),
        };
        self.press.set(press);
        self.update_channel();
    }

    fn drag_update(&self, dx: f64, dy: f64) {
        match self.press.get() {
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
            Some(press @ (Press::Band { .. } | Press::Label { .. })) => {
                if dx.abs() < CLICK_SLOP && dy.abs() < CLICK_SLOP {
                    return;
                }
                // From here on the display is held and moved.
                let (press, mut view) = match press {
                    Press::Band { view, x, .. } => (
                        Press::Band {
                            view,
                            x,
                            moved: true,
                        },
                        view,
                    ),
                    Press::Label { view, index, .. } => (
                        Press::Label {
                            view,
                            index,
                            moved: true,
                        },
                        view,
                    ),
                    _ => return,
                };
                self.press.set(Some(press));
                self.show_cursor();
                view.pan(dx / self.width());
                self.set_view(view);
            }
            None => {}
        }
    }

    fn drag_end(&self, dx: f64, dy: f64) {
        // A press without movement is a click, which tunes: to the place,
        // or to what the name clicked on stands for.
        let press = self.press.take();
        self.show_cursor();
        self.update_channel();
        if dx.abs() >= CLICK_SLOP || dy.abs() >= CLICK_SLOP {
            return;
        }
        match press {
            Some(Press::Band { view, x, .. }) => {
                self.emit(ViewAction::Tune(pointed_at(view, x, self.width())));
            }
            Some(Press::Label { index, .. }) => {
                let station = self
                    .annotations
                    .borrow()
                    .labels
                    .get(index)
                    .map(|label| label.station.clone());
                if let Some(station) = station {
                    self.emit(ViewAction::Station {
                        freq_hz: station.freq_hz,
                        mode: station.mode,
                    });
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zones() {
        // A plot 200 pixels high.
        assert_eq!(zone_at(10.0, 100.0, 200.0, None), Zone::Levels);
        assert_eq!(zone_at(300.0, 100.0, 200.0, None), Zone::Band);
        assert_eq!(zone_at(300.0, 203.0, 200.0, None), Zone::Split);
        assert_eq!(zone_at(10.0, 197.0, 200.0, None), Zone::Split);
        // The waterfall has no level scale.
        assert_eq!(zone_at(10.0, 400.0, 200.0, None), Zone::Band);
    }

    #[test]
    fn the_level_under_the_pointer() {
        // Four bins over 7.0 to 7.4 MHz; the second has no data.
        let levels = [1u8, 0, 81, 201];
        let range = (7.0e6, 7.4e6);
        assert_eq!(level_at(&levels, range, 7.05e6), Some(-180.0));
        assert_eq!(level_at(&levels, range, 7.15e6), None);
        assert_eq!(level_at(&levels, range, 7.25e6), Some(-120.0));
        assert_eq!(level_at(&levels, range, 7.39e6), Some(-30.0));
        // Outside the row, and with no row at all.
        assert_eq!(level_at(&levels, range, 7.4e6), None);
        assert_eq!(level_at(&levels, range, 6.9e6), None);
        assert_eq!(level_at(&[], range, 7.1e6), None);
    }

    #[test]
    fn pointing_gives_round_frequencies() {
        // 768 kHz across 1000 pixels: a pixel is 768 Hz, so hundreds.
        let wide = View::new(7_100_000.0, 768_000.0);
        assert_eq!(pointed_at(wide, 500.0, 1000.0), 7_100_000.0);
        assert_eq!(pointed_at(wide, 630.0, 1000.0), 7_199_800.0);
        // 20 kHz across 1000 pixels: tens.
        let near = View::new(7_100_000.0, 20_000.0);
        assert_eq!(pointed_at(near, 617.3, 1000.0), 7_102_350.0);
        // Never coarser than a kilohertz, nor finer than a hertz.
        let whole = View::new(100e6, 20e6);
        assert_eq!(pointed_at(whole, 1.0, 1000.0) % 1000.0, 0.0);
    }

    #[test]
    fn passband_edges_can_be_taken_hold_of() {
        let edges = Some((400.0, 430.0));
        assert_eq!(zone_at(398.0, 100.0, 200.0, edges), Zone::Edge(Edge::Low));
        assert_eq!(zone_at(433.0, 100.0, 200.0, edges), Zone::Edge(Edge::High));
        // Between them, and beside them, a click still tunes.
        assert_eq!(zone_at(415.0, 100.0, 200.0, edges), Zone::Band);
        assert_eq!(zone_at(440.0, 100.0, 200.0, edges), Zone::Band);
        // Not on the waterfall, where the passband is not drawn.
        assert_eq!(zone_at(400.0, 300.0, 200.0, edges), Zone::Band);
        // A passband only a few pixels wide: the nearer edge.
        let narrow = Some((400.0, 403.0));
        assert_eq!(zone_at(401.0, 100.0, 200.0, narrow), Zone::Edge(Edge::Low));
        assert_eq!(zone_at(402.0, 100.0, 200.0, narrow), Zone::Edge(Edge::High));
    }
}
