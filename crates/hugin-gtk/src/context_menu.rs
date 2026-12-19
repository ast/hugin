//! The menu that the secondary button brings up on the display: what one
//! wants to do at that spot. Every item only names an action; the menu has
//! no doings of its own.

use crate::format::format_hz;
use crate::palette::Palette;
use gtk::gio;
use gtk::glib;
use gtk::glib::prelude::*;

/// Trace decay speeds offered, in dB per second.
const DECAYS: [(&str, f64); 4] = [
    ("Off", 0.0),
    ("Slow", 10.0),
    ("Medium", 30.0),
    ("Fast", 60.0),
];

const SHAPES: [(&str, &str); 3] = [("Sharp", "sharp"), ("Normal", "normal"), ("Soft", "soft")];

/// What the menu is made from.
pub struct MenuContent<'a> {
    /// The frequency the menu was opened over, in Hz.
    pub freq_hz: f64,
    /// Demodulators on offer: id and name.
    pub modes: &'a [(String, String)],
    /// Labels of the filter presets of the mode in use.
    pub presets: &'a [String],
    /// The mode's filter has a shape to choose.
    pub has_shape: bool,
    /// The key bound to an action on the display, if any, to show beside
    /// its item. Keys that work anywhere GTK shows by itself.
    pub key: &'a dyn Fn(&str, Option<&glib::Variant>) -> Option<String>,
}

fn item(
    content: &MenuContent,
    label: &str,
    action: &str,
    target: Option<glib::Variant>,
) -> gio::MenuItem {
    let item = gio::MenuItem::new(Some(label), None);
    item.set_action_and_target_value(Some(&format!("app.{action}")), target.as_ref());
    if let Some(key) = (content.key)(action, target.as_ref()) {
        item.set_attribute_value("accel", Some(&key.to_variant()));
    }
    item
}

/// Builds the menu.
pub fn build(content: &MenuContent) -> gio::Menu {
    let plain = |label: &str, action: &str| item(content, label, action, None);
    let menu = gio::Menu::new();

    let here = gio::Menu::new();
    here.append_item(&plain("Tune here", "tune-here"));
    here.append_item(&plain("Centre receiver here", "center-here"));
    menu.append_section(Some(&format_hz(content.freq_hz, 1.0)), &here);

    let channel = gio::Menu::new();
    let modes = gio::Menu::new();
    for (id, name) in content.modes {
        modes.append_item(&item(content, name, "mode", Some(id.to_variant())));
    }
    channel.append_submenu(Some("Mode"), &modes);
    if !content.presets.is_empty() || content.has_shape {
        let filter = gio::Menu::new();
        let presets = gio::Menu::new();
        for label in content.presets {
            presets.append_item(&item(content, label, "preset", Some(label.to_variant())));
        }
        filter.append_section(None, &presets);
        if content.has_shape {
            let shapes = gio::Menu::new();
            for (label, value) in SHAPES {
                let target = ("shape", value).to_variant();
                shapes.append_item(&item(content, label, "channel-param", Some(target)));
            }
            filter.append_section(Some("Shape"), &shapes);
        }
        channel.append_submenu(Some("Filter"), &filter);
    }
    channel.append_item(&item(
        content,
        "Bookmark the channel",
        "bookmark-add",
        Some("".to_variant()),
    ));
    menu.append_section(None, &channel);

    let view = gio::Menu::new();
    view.append_item(&plain("Zoom in here", "zoom-in"));
    view.append_item(&plain("Zoom out", "zoom-out"));
    view.append_item(&plain("Whole band", "view-all"));
    view.append_item(&plain("Go to channel", "view-channel"));
    menu.append_section(None, &view);

    let display = gio::Menu::new();
    display.append_item(&plain("Fit levels to signal", "fit-levels"));
    display.append_item(&plain("Reset display", "reset-display"));
    let decays = gio::Menu::new();
    for (label, decay) in DECAYS {
        decays.append_item(&item(content, label, "decay", Some(decay.to_variant())));
    }
    display.append_submenu(Some("Trace decay"), &decays);
    display.append_item(&plain("Peak hold", "peak-hold"));
    let palettes = gio::Menu::new();
    for palette in Palette::ALL {
        palettes.append_item(&item(
            content,
            palette.label(),
            "palette",
            Some(palette.name().to_variant()),
        ));
    }
    display.append_submenu(Some("Waterfall colours"), &palettes);
    display.append_item(&plain("Band strip", "bands"));
    display.append_item(&plain("Station names", "labels"));
    display.append_item(&plain("Settings panel", "panel"));
    menu.append_section(None, &display);

    menu
}
