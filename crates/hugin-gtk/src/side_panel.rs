//! The panel of settings beside the display, in three groups ordered by how
//! often they are used: the channel being listened to, the receiver
//! hardware, and the display.

use crate::param_group::{ParamGroup, row};
use gtk::prelude::*;
use hugin_proto::{ChannelState, EngineState, WindowKind};
use hugin_types::ParamValue;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// FFT lengths offered.
const FFT_SIZES: [(&str, u32); 5] = [
    ("16k", 1 << 14),
    ("64k", 1 << 16),
    ("256k", 1 << 18),
    ("1M", 1 << 20),
    ("4M", 1 << 22),
];

const WINDOWS: [(&str, WindowKind); 3] = [
    ("Hann", WindowKind::Hann),
    ("Hamming", WindowKind::Hamming),
    ("Blackman-Harris", WindowKind::BlackmanHarris),
];

/// Trace decay speeds offered, in dB per second.
const DECAYS: [(&str, Option<f32>); 4] = [
    ("Off", None),
    ("Slow", Some(10.0)),
    ("Medium", Some(30.0)),
    ("Fast", Some(60.0)),
];

const DEFAULT_DECAY: u32 = 2;

/// Width of the panel in pixels.
const PANEL_WIDTH: i32 = 330;

/// Something the user did in the panel.
#[derive(Debug, Clone, PartialEq)]
pub enum PanelAction {
    ChannelParam(String, ParamValue),
    DeviceParam(String, ParamValue),
    /// Start or stop streaming.
    Run(bool),
    SampleRate(f64),
    FftSize(u32),
    Window(WindowKind),
    RowsPerSecond(f32),
    /// Trace decay in dB per second, or none.
    Decay(Option<f32>),
    /// Fixed display levels in dBFS (weakest, strongest), or automatic.
    Levels(Option<(f32, f32)>),
}

type ActionHandler = Rc<dyn Fn(PanelAction)>;

pub struct SidePanel {
    root: gtk::Revealer,
    channel: Rc<ParamGroup>,
    receiver: Rc<ParamGroup>,
    run: gtk::Switch,
    sample_rate: gtk::DropDown,
    sample_rate_names: gtk::StringList,
    sample_rates: RefCell<Vec<f64>>,
    fft: gtk::DropDown,
    window: gtk::DropDown,
    rows_per_s: gtk::SpinButton,
    decay: gtk::DropDown,
    auto_levels: gtk::Switch,
    level_low: gtk::SpinButton,
    level_high: gtk::SpinButton,
    on_action: RefCell<Option<ActionHandler>>,
    /// Controls are being set from engine state, not by the user.
    syncing: Cell<bool>,
}

/// A titled, collapsible group of rows.
fn section(title: &str, content: &gtk::Box) -> gtk::Expander {
    content.set_margin_top(6);
    content.set_margin_bottom(10);
    let heading = gtk::Label::new(Some(title));
    heading.add_css_class("heading");
    let expander = gtk::Expander::new(None);
    expander.set_label_widget(Some(&heading));
    expander.set_expanded(true);
    expander.set_child(Some(content));
    expander
}

impl SidePanel {
    pub fn new() -> Rc<SidePanel> {
        let channel = ParamGroup::new();
        let receiver = ParamGroup::new();

        // Receiver: run, sample rate, then whatever the hardware offers.
        let run = gtk::Switch::new();
        let sample_rate_names = gtk::StringList::new(&[]);
        let sample_rate =
            gtk::DropDown::new(Some(sample_rate_names.clone()), gtk::Expression::NONE);
        let receiver_box = gtk::Box::new(gtk::Orientation::Vertical, 6);
        receiver_box.append(&row("Streaming", &run));
        receiver_box.append(&row("Sample rate", &sample_rate));
        receiver_box.append(receiver.widget());

        // Display.
        let fft = gtk::DropDown::from_strings(&FFT_SIZES.map(|(label, _)| label));
        fft.set_tooltip_text(Some(
            "FFT length: longer shows finer frequency detail but blurs short signals in time",
        ));
        let window = gtk::DropDown::from_strings(&WINDOWS.map(|(label, _)| label));
        window.set_tooltip_text(Some(
            "Hann is sharpest; Blackman-Harris hides less next to strong signals",
        ));
        let rows_per_s = gtk::SpinButton::with_range(1.0, 60.0, 1.0);
        rows_per_s.set_tooltip_text(Some("Spectrum rows per second: the speed of the waterfall"));
        let decay = gtk::DropDown::from_strings(&DECAYS.map(|(label, _)| label));
        decay.set_selected(DEFAULT_DECAY);
        decay.set_tooltip_text(Some("How fast the trace falls after a signal disappears"));
        let auto_levels = gtk::Switch::new();
        auto_levels.set_active(true);
        let level_low = gtk::SpinButton::with_range(-200.0, 0.0, 5.0);
        let level_high = gtk::SpinButton::with_range(-190.0, 20.0, 5.0);
        let display_box = gtk::Box::new(gtk::Orientation::Vertical, 6);
        display_box.append(&row("FFT length", &fft));
        display_box.append(&row("Window", &window));
        display_box.append(&row("Rows per second", &rows_per_s));
        display_box.append(&row("Trace decay", &decay));
        display_box.append(&row("Automatic levels", &auto_levels));
        display_box.append(&row("Weakest (dBFS)", &level_low));
        display_box.append(&row("Strongest (dBFS)", &level_high));

        let channel_box = gtk::Box::new(gtk::Orientation::Vertical, 6);
        channel_box.append(channel.widget());

        let groups = gtk::Box::new(gtk::Orientation::Vertical, 4);
        groups.set_margin_start(10);
        groups.set_margin_end(10);
        groups.set_margin_top(8);
        groups.append(&section("Channel", &channel_box));
        groups.append(&section("Receiver", &receiver_box));
        groups.append(&section("Display", &display_box));

        let scroller = gtk::ScrolledWindow::new();
        scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        // A fixed width: the rows inside would otherwise either stretch to
        // take half the window or shrink until their labels are cut off.
        scroller.set_width_request(PANEL_WIDTH);
        scroller.set_hexpand(false);
        scroller.set_child(Some(&groups));

        let root = gtk::Revealer::new();
        root.set_transition_type(gtk::RevealerTransitionType::SlideRight);
        root.set_reveal_child(true);
        root.set_hexpand(false);
        root.set_child(Some(&scroller));

        let panel = Rc::new(SidePanel {
            root,
            channel,
            receiver,
            run,
            sample_rate,
            sample_rate_names,
            sample_rates: RefCell::new(Vec::new()),
            fft,
            window,
            rows_per_s,
            decay,
            auto_levels,
            level_low,
            level_high,
            on_action: RefCell::new(None),
            syncing: Cell::new(false),
        });
        panel.connect();
        panel
    }

    /// Reports what the user does, but not what `sync` sets.
    fn emit(&self, action: PanelAction) {
        if self.syncing.get() {
            return;
        }
        let handler = self.on_action.borrow().clone();
        if let Some(handler) = handler {
            handler(action);
        }
    }

    fn connect(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        let emit = move |action: PanelAction| {
            if let Some(panel) = weak.upgrade() {
                panel.emit(action);
            }
        };

        let send = emit.clone();
        self.channel
            .on_change(move |id, value| send(PanelAction::ChannelParam(id.to_string(), value)));
        let send = emit.clone();
        self.receiver
            .on_change(move |id, value| send(PanelAction::DeviceParam(id.to_string(), value)));

        let send = emit.clone();
        self.run
            .connect_active_notify(move |run| send(PanelAction::Run(run.is_active())));

        let (send, panel) = (emit.clone(), Rc::downgrade(self));
        self.sample_rate.connect_selected_notify(move |dropdown| {
            let Some(panel) = panel.upgrade() else { return };
            let rate = panel
                .sample_rates
                .borrow()
                .get(dropdown.selected() as usize)
                .copied();
            if let Some(rate) = rate {
                send(PanelAction::SampleRate(rate));
            }
        });

        let send = emit.clone();
        self.fft.connect_selected_notify(move |dropdown| {
            if let Some((_, size)) = FFT_SIZES.get(dropdown.selected() as usize) {
                send(PanelAction::FftSize(*size));
            }
        });
        let send = emit.clone();
        self.window.connect_selected_notify(move |dropdown| {
            if let Some((_, window)) = WINDOWS.get(dropdown.selected() as usize) {
                send(PanelAction::Window(*window));
            }
        });
        let send = emit.clone();
        self.rows_per_s.connect_value_changed(move |spin| {
            send(PanelAction::RowsPerSecond(spin.value() as f32))
        });
        let send = emit.clone();
        self.decay.connect_selected_notify(move |dropdown| {
            if let Some((_, decay)) = DECAYS.get(dropdown.selected() as usize) {
                send(PanelAction::Decay(*decay));
            }
        });

        // The level controls act together: fixed levels while automatic is off.
        let panel = Rc::downgrade(self);
        let levels_changed = move || {
            let Some(panel) = panel.upgrade() else { return };
            let automatic = panel.auto_levels.is_active();
            panel.level_low.set_sensitive(!automatic);
            panel.level_high.set_sensitive(!automatic);
            let fixed = (
                panel.level_low.value() as f32,
                panel.level_high.value() as f32,
            );
            // A range needs some height to be drawable.
            let fixed = (fixed.0, fixed.1.max(fixed.0 + 10.0));
            panel.emit(PanelAction::Levels((!automatic).then_some(fixed)));
        };
        let changed = levels_changed.clone();
        self.auto_levels.connect_active_notify(move |_| changed());
        let changed = levels_changed.clone();
        self.level_low.connect_value_changed(move |_| changed());
        self.level_high
            .connect_value_changed(move |_| levels_changed());
        self.level_low.set_sensitive(false);
        self.level_high.set_sensitive(false);
    }

    pub fn widget(&self) -> &gtk::Revealer {
        &self.root
    }

    pub fn on_action(&self, handler: impl Fn(PanelAction) + 'static) {
        *self.on_action.borrow_mut() = Some(Rc::new(handler));
    }

    pub fn set_revealed(&self, revealed: bool) {
        self.root.set_reveal_child(revealed);
    }

    /// The decay currently chosen, in dB per second.
    pub fn decay(&self) -> Option<f32> {
        DECAYS
            .get(self.decay.selected() as usize)
            .and_then(|(_, decay)| *decay)
    }

    /// Brings every control in line with the engine. `levels` is the range
    /// the display is using, shown while it is chosen automatically.
    pub fn sync(&self, state: &EngineState, channel: Option<&ChannelState>, levels: (f32, f32)) {
        self.syncing.set(true);

        self.channel
            .update(channel.map_or(&[][..], |channel| &channel.params));

        let device = state.device.as_ref();
        self.receiver
            .update(device.map_or(&[][..], |device| &device.params));
        self.run.set_sensitive(device.is_some());
        self.run
            .set_active(device.is_some_and(|device| device.streaming));
        let rates = device.map_or(Vec::new(), |device| device.sample_rates.clone());
        if *self.sample_rates.borrow() != rates {
            let labels: Vec<String> = rates
                .iter()
                .map(|rate| format!("{} kS/s", rate / 1e3))
                .collect();
            let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
            self.sample_rate_names
                .splice(0, self.sample_rate_names.n_items(), &labels);
            *self.sample_rates.borrow_mut() = rates;
        }
        self.sample_rate.set_sensitive(device.is_some());
        let current = device.and_then(|device| {
            self.sample_rates
                .borrow()
                .iter()
                .position(|&r| r == device.sample_rate)
        });
        if let Some(index) = current {
            self.sample_rate.set_selected(index as u32);
        }

        if let Some(index) = FFT_SIZES
            .iter()
            .position(|&(_, size)| size == state.spectrum.fft_size)
        {
            self.fft.set_selected(index as u32);
        }
        if let Some(index) = WINDOWS
            .iter()
            .position(|&(_, window)| window == state.spectrum.window)
        {
            self.window.set_selected(index as u32);
        }
        self.rows_per_s.set_value(state.spectrum.rows_per_s as f64);
        self.syncing.set(false);
        self.show_levels(levels);
    }

    /// Shows the levels the display is using while they are chosen
    /// automatically, so that switching to fixed levels starts from them.
    pub fn show_levels(&self, levels: (f32, f32)) {
        if !self.auto_levels.is_active() {
            return;
        }
        let low = (levels.0 / 5.0).round() as f64 * 5.0;
        let high = (levels.1 / 5.0).round() as f64 * 5.0;
        if self.level_low.value() == low && self.level_high.value() == high {
            return;
        }
        self.syncing.set(true);
        self.level_low.set_value(low);
        self.level_high.set_value(high);
        self.syncing.set(false);
    }
}
