//! The controls above the display: what is listened to and how, the
//! receiver's centre frequency, and the volume.

mod top_bar_action;

pub use top_bar_action::TopBarAction;

use crate::frequency_display::FrequencyDisplay;
use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use hugin_proto::DemodDesc;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Who is told what the user does in the top bar.
type ActionHandler = Rc<dyn Fn(TopBarAction)>;

mod imp {
    use super::*;

    pub struct TopBar {
        pub(super) panel_toggle: gtk::ToggleButton,
        /// The frequency being listened to.
        pub(super) tuned: FrequencyDisplay,
        /// The frequency the receiver hardware is centred on.
        pub(super) center: FrequencyDisplay,
        pub(super) mode: gtk::DropDown,
        pub(super) mode_names: gtk::StringList,
        /// Demodulator ids, in the order of the mode selector.
        pub(super) modes: RefCell<Vec<String>>,
        pub(super) filter: gtk::DropDown,
        pub(super) filter_names: gtk::StringList,
        /// The presets in the filter selector, which ends with an entry
        /// for settings that are none of them.
        pub(super) presets: RefCell<Vec<String>>,
        /// The mode and the filter entry last shown or chosen. A selection
        /// equal to these is no news: GTK may report a selection the
        /// program made only after the program is done making it, when it
        /// can no longer be told from the user's.
        pub(super) known_mode: RefCell<Option<String>>,
        pub(super) known_filter: Cell<Option<usize>>,
        pub(super) volume: gtk::Scale,
        pub(super) on_action: RefCell<Option<ActionHandler>>,
        /// Controls are being set by the program, not by the user.
        pub(super) syncing: Cell<bool>,
    }

    impl Default for TopBar {
        fn default() -> Self {
            let mode_names = gtk::StringList::new(&[]);
            let filter_names = gtk::StringList::new(&[]);
            TopBar {
                filter: gtk::DropDown::new(Some(filter_names.clone()), gtk::Expression::NONE),
                filter_names,
                presets: RefCell::new(Vec::new()),
                known_mode: RefCell::new(None),
                known_filter: Cell::new(None),
                panel_toggle: gtk::ToggleButton::new(),
                tuned: FrequencyDisplay::new(2.3),
                center: FrequencyDisplay::new(1.25),
                mode: gtk::DropDown::new(Some(mode_names.clone()), gtk::Expression::NONE),
                mode_names,
                modes: RefCell::new(Vec::new()),
                volume: gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 1.0, 0.01),
                on_action: RefCell::new(None),
                syncing: Cell::new(false),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for TopBar {
        const NAME: &'static str = "HuginTopBar";
        type Type = super::TopBar;
        type ParentType = gtk::Box;
    }

    impl ObjectImpl for TopBar {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.set_spacing(12);
            obj.set_margin_start(8);
            obj.set_margin_end(8);
            obj.set_margin_top(6);
            obj.set_margin_bottom(6);

            self.panel_toggle.set_icon_name("sidebar-show-symbolic");
            self.panel_toggle.set_active(true);
            self.panel_toggle.set_valign(gtk::Align::Center);
            self.panel_toggle
                .set_tooltip_text(Some("Show or hide the settings panel"));

            self.tuned.set_tooltip_text(Some(
                "Tuned frequency. Scroll over a digit or click its upper or lower half to change \
                 it; right-click clears the digits below; type a number in MHz and press Enter.",
            ));
            self.center.set_tooltip_text(Some(
                "Centre frequency of the receiver hardware. Changed like the tuned frequency.",
            ));
            self.mode.set_tooltip_text(Some("Demodulator"));
            self.mode.set_valign(gtk::Align::Center);
            self.filter.set_tooltip_text(Some(
                "Filter width. The settings panel has the individual settings, and the edges \
                 of the passband can be dragged on the display.",
            ));
            self.filter.set_valign(gtk::Align::Center);
            self.filter.set_visible(false);
            self.volume.set_draw_value(false);
            self.volume.set_width_request(160);
            self.volume.set_tooltip_text(Some("Volume"));

            // What is heard, large and first; what the hardware is set to,
            // smaller and apart. Each has its caption, so neither can be
            // taken for the other.
            let captioned = |caption: &str, display: &FrequencyDisplay| {
                let label = gtk::Label::new(Some(caption));
                label.set_xalign(0.0);
                label.add_css_class("caption");
                label.add_css_class("dim-label");
                let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
                column.set_valign(gtk::Align::Center);
                column.append(&label);
                column.append(display);
                column
            };
            let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            spacer.set_hexpand(true);
            obj.append(&self.panel_toggle);
            obj.append(&captioned("TUNED  ·  Hz", &self.tuned));
            // The mode belongs to the tuned channel, so it sits beside it.
            obj.append(&self.mode);
            obj.append(&self.filter);
            obj.append(&spacer);
            obj.append(&captioned("RECEIVER CENTRE  ·  Hz", &self.center));
            obj.append(&gtk::Label::new(Some("Volume")));
            obj.append(&self.volume);

            self.panel_toggle.connect_toggled(glib::clone!(
                #[weak]
                obj,
                move |toggle| obj
                    .imp()
                    .emit(TopBarAction::PanelRevealed(toggle.is_active()))
            ));
            self.tuned.on_change(glib::clone!(
                #[weak]
                obj,
                move |hz| obj.imp().emit(TopBarAction::Tune(hz))
            ));
            self.center.on_change(glib::clone!(
                #[weak]
                obj,
                move |hz| obj.imp().emit(TopBarAction::Center(hz))
            ));
            self.mode.connect_selected_notify(glib::clone!(
                #[weak]
                obj,
                move |_| {
                    let imp = obj.imp();
                    let Some(mode) = obj.mode() else { return };
                    if imp.syncing.get() || imp.known_mode.borrow().as_ref() == Some(&mode) {
                        return;
                    }
                    *imp.known_mode.borrow_mut() = Some(mode.clone());
                    imp.emit(TopBarAction::Mode(mode));
                }
            ));
            self.filter.connect_selected_notify(glib::clone!(
                #[weak]
                obj,
                move |filter| {
                    let imp = obj.imp();
                    let index = filter.selected() as usize;
                    if imp.syncing.get() || imp.known_filter.get() == Some(index) {
                        return;
                    }
                    imp.known_filter.set(Some(index));
                    // The last entry stands for settings that are no preset.
                    if index < imp.presets.borrow().len() {
                        imp.emit(TopBarAction::Preset(index));
                    }
                }
            ));
            self.volume.connect_value_changed(glib::clone!(
                #[weak]
                obj,
                move |volume| obj.imp().emit(TopBarAction::Volume(volume.value()))
            ));
        }
    }

    impl WidgetImpl for TopBar {}
    impl BoxImpl for TopBar {}

    impl TopBar {
        /// Reports what the user does, but not what the program sets.
        fn emit(&self, action: TopBarAction) {
            if self.syncing.get() {
                return;
            }
            let handler = self.on_action.borrow().clone();
            if let Some(handler) = handler {
                handler(action);
            }
        }
    }
}

glib::wrapper! {
    pub struct TopBar(ObjectSubclass<imp::TopBar>)
        @extends gtk::Box, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

impl TopBar {
    pub fn new() -> TopBar {
        glib::Object::new()
    }

    /// Sets who is told what the user does.
    pub fn on_action(&self, handler: impl Fn(TopBarAction) + 'static) {
        *self.imp().on_action.borrow_mut() = Some(Rc::new(handler));
    }

    /// Runs `set` without its changes counting as the user's.
    fn quietly(&self, set: impl FnOnce(&imp::TopBar)) {
        let imp = self.imp();
        let was = imp.syncing.replace(true);
        set(imp);
        imp.syncing.set(was);
    }

    /// Fills the mode selector with the engine's demodulators.
    pub fn set_modes(&self, demods: &[DemodDesc]) {
        self.quietly(|imp| {
            let names: Vec<&str> = demods.iter().map(|demod| demod.name.as_str()).collect();
            imp.mode_names.splice(0, imp.mode_names.n_items(), &names);
            *imp.modes.borrow_mut() = demods.iter().map(|demod| demod.id.clone()).collect();
        });
    }

    /// The id of the demodulator chosen in the mode selector.
    pub fn mode(&self) -> Option<String> {
        let imp = self.imp();
        imp.modes
            .borrow()
            .get(imp.mode.selected() as usize)
            .cloned()
    }

    /// Shows `demod` in the mode selector.
    pub fn show_mode(&self, demod: &str) {
        self.quietly(|imp| {
            let index = imp.modes.borrow().iter().position(|id| id == demod);
            if let Some(index) = index {
                *imp.known_mode.borrow_mut() = Some(demod.to_string());
                if imp.mode.selected() != index as u32 {
                    imp.mode.set_selected(index as u32);
                }
            }
        });
    }

    /// Shows the filter presets of the current mode by their labels, and
    /// which of them is in use, if any. Without a channel there is nothing
    /// to set.
    pub fn show_presets(&self, labels: &[String], active: Option<usize>, has_channel: bool) {
        self.quietly(|imp| {
            if *imp.presets.borrow() != labels {
                let mut names: Vec<&str> = labels.iter().map(String::as_str).collect();
                names.push("Custom");
                imp.filter_names
                    .splice(0, imp.filter_names.n_items(), &names);
                *imp.presets.borrow_mut() = labels.to_vec();
            }
            imp.filter.set_visible(!labels.is_empty());
            imp.filter.set_sensitive(has_channel);
            let index = active.unwrap_or(labels.len());
            imp.known_filter.set(Some(index));
            if imp.filter.selected() != index as u32 {
                imp.filter.set_selected(index as u32);
            }
        });
    }

    /// Shows the tuned frequency: `dimmed` when there is no channel yet,
    /// `warning` when it lies outside the receiver's band.
    pub fn show_tuned(&self, hz: f64, dimmed: bool, warning: bool) {
        self.imp().tuned.show(hz, dimmed, warning);
    }

    /// Shows the receiver's centre frequency, if a receiver is open.
    pub fn show_center(&self, hz: Option<f64>) {
        self.imp()
            .center
            .show(hz.unwrap_or(0.0), hz.is_none(), false);
    }

    pub fn show_volume(&self, position: f64) {
        self.quietly(|imp| imp.volume.set_value(position.clamp(0.0, 1.0)));
    }

    pub fn show_panel_revealed(&self, revealed: bool) {
        self.quietly(|imp| imp.panel_toggle.set_active(revealed));
    }
}

impl Default for TopBar {
    fn default() -> Self {
        TopBar::new()
    }
}
