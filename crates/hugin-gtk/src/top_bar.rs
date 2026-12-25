//! The line above the display: the frequency listened to, the receiver's
//! centre frequency, how strong the signal is, and the volume.

mod top_bar_action;

pub use top_bar_action::TopBarAction;

use crate::frequency_display::FrequencyDisplay;
use crate::level_meter::LevelMeter;
use crate::style::legend;
use crate::theme::{GAP, GAP_WIDE, MARGIN};
use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Who is told what the user does in the top bar.
type ActionHandler = Rc<dyn Fn(TopBarAction)>;

/// The loudspeaker that stands for a volume position from 0 to 1.
fn volume_icon(position: f64, muted: bool) -> &'static str {
    if muted || position <= 0.0 {
        "audio-volume-muted-symbolic"
    } else if position < 0.34 {
        "audio-volume-low-symbolic"
    } else if position < 0.67 {
        "audio-volume-medium-symbolic"
    } else {
        "audio-volume-high-symbolic"
    }
}

mod imp {
    use super::*;

    pub struct TopBar {
        pub(super) panel_toggle: gtk::ToggleButton,
        /// The frequency being listened to.
        pub(super) tuned: FrequencyDisplay,
        /// The frequency the receiver hardware is centred on.
        pub(super) center: FrequencyDisplay,
        pub(super) volume: gtk::Scale,
        pub(super) mute: gtk::ToggleButton,
        pub(super) meter: LevelMeter,
        /// The level in figures, beside the bar.
        pub(super) level: gtk::Label,
        pub(super) menu: gtk::MenuButton,
        pub(super) on_action: RefCell<Option<ActionHandler>>,
        /// Controls are being set by the program, not by the user.
        pub(super) syncing: Cell<bool>,
    }

    impl Default for TopBar {
        fn default() -> Self {
            TopBar {
                panel_toggle: gtk::ToggleButton::new(),
                tuned: FrequencyDisplay::new(2.3),
                center: FrequencyDisplay::new(1.6),
                volume: gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 1.0, 0.01),
                mute: gtk::ToggleButton::new(),
                meter: LevelMeter::new(),
                level: gtk::Label::new(Some("—")),
                menu: gtk::MenuButton::new(),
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
            obj.set_spacing(GAP_WIDE);
            obj.set_margin_start(MARGIN);
            obj.set_margin_end(MARGIN);
            obj.set_margin_top(GAP);
            obj.set_margin_bottom(GAP);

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
            self.volume.set_draw_value(false);
            self.volume.set_width_request(140);
            self.volume.set_valign(gtk::Align::Center);
            self.volume.set_tooltip_text(Some("Volume"));
            // The loudspeaker says how loud it is, and a click silences it.
            self.mute.set_icon_name("audio-volume-medium-symbolic");
            self.mute.set_valign(gtk::Align::Center);
            self.mute.add_css_class("flat");
            self.mute
                .set_tooltip_text(Some("Silence the sound, or let it be heard again"));

            // What is heard, large and first; what the hardware is set to,
            // smaller beside it. Each has its caption, so neither can be
            // taken for the other.
            let captioned = |caption: &str, display: &FrequencyDisplay| {
                let label = legend(caption);
                let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
                column.set_valign(gtk::Align::Center);
                column.append(&label);
                column.append(display);
                column
            };
            let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            spacer.set_hexpand(true);
            obj.append(&self.panel_toggle);
            obj.append(&captioned("Tuned · Hz", &self.tuned));
            obj.append(&captioned("Receiver centre · Hz", &self.center));
            // How strong what is heard is, beside what it is.
            self.level.add_css_class("numeric");
            self.level.set_xalign(1.0);
            self.level.set_width_chars(4);
            self.meter.set_valign(gtk::Align::Center);
            let reading = gtk::Box::new(gtk::Orientation::Horizontal, GAP);
            reading.append(&self.meter);
            reading.append(&self.level);
            let signal = gtk::Box::new(gtk::Orientation::Vertical, 2);
            signal.set_valign(gtk::Align::Center);
            signal.set_tooltip_text(Some(
                "Level of the signal in the channel's passband, in dB below the \
                 receiver's full scale, and the strongest it has lately been",
            ));
            signal.append(&legend("Signal · dBFS"));
            signal.append(&reading);
            obj.append(&signal);
            obj.append(&spacer);
            let sound = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            sound.append(&self.mute);
            sound.append(&self.volume);
            obj.append(&sound);
            self.menu.set_icon_name("open-menu-symbolic");
            self.menu.set_valign(gtk::Align::Center);
            self.menu.add_css_class("flat");
            self.menu.set_tooltip_text(Some("Menu"));
            obj.append(&self.menu);

            self.mute.connect_toggled(glib::clone!(
                #[weak]
                obj,
                move |button| {
                    let imp = obj.imp();
                    if !imp.syncing.get() {
                        imp.emit(TopBarAction::Mute(button.is_active()));
                    }
                }
            ));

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

    /// Shows the level of the signal listened to, in dBFS, or with
    /// `None` that there is none.
    pub fn show_level(&self, dbfs: Option<f32>) {
        let imp = self.imp();
        imp.meter.set(dbfs);
        let text = dbfs.map_or("—".to_string(), |dbfs| format!("{dbfs:.0}"));
        if imp.level.text() != text {
            imp.level.set_text(&text);
        }
    }

    /// Sets what the menu at the end of the bar offers.
    pub fn set_menu(&self, menu: &gtk::gio::Menu) {
        self.imp().menu.set_menu_model(Some(menu));
    }

    /// Shows where the volume is set, and whether the sound is silenced.
    pub fn show_volume(&self, position: f64, muted: bool) {
        self.quietly(|imp| {
            imp.volume.set_value(position.clamp(0.0, 1.0));
            imp.mute.set_active(muted);
            imp.mute.set_icon_name(volume_icon(position, muted));
        });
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_loudspeaker_follows_the_volume() {
        assert_eq!(volume_icon(0.5, false), "audio-volume-medium-symbolic");
        assert_eq!(volume_icon(0.1, false), "audio-volume-low-symbolic");
        assert_eq!(volume_icon(0.9, false), "audio-volume-high-symbolic");
        assert_eq!(volume_icon(0.9, true), "audio-volume-muted-symbolic");
        assert_eq!(volume_icon(0.0, false), "audio-volume-muted-symbolic");
    }
}
