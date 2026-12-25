//! The program's menu, at the end of the top bar: what is not about the
//! frequency under the pointer (that is the display's own menu) and has
//! no control of its own.

use gtk::gio;
use gtk::prelude::*;

/// What stands for the engine on this machine in the `engine` action.
const LOCAL: &str = hugin_client::EngineRef::LOCAL;

/// Builds the menu. Its items are actions, so the keys bound to them
/// anywhere in the window are shown by GTK itself. Returned with it is
/// the list of engines to choose among, which `set_engines` fills.
pub fn build() -> (gio::Menu, gio::Menu) {
    let menu = gio::Menu::new();
    let engines = gio::Menu::new();
    set_engines(&engines, &[]);
    menu.append_submenu(Some("Engine"), &engines);
    let data = gio::Menu::new();
    data.append(
        Some("Fetch schedules and space weather"),
        Some("app.data-update"),
    );
    data.append(Some("Read the band plan again"), Some("app.plan-reload"));
    menu.append_section(None, &data);
    let help = gio::Menu::new();
    help.append(Some("Keyboard shortcuts"), Some("app.shortcuts"));
    help.append(Some("About Hugin"), Some("app.about"));
    menu.append_section(None, &help);
    let end = gio::Menu::new();
    end.append(Some("Quit"), Some("app.quit"));
    menu.append_section(None, &end);
    (menu, engines)
}

/// Lists the engines to choose among: the one on this machine, and
/// `others` as (what is shown, what the `engine` action is given).
pub fn set_engines(engines: &gio::Menu, others: &[(String, String)]) {
    engines.remove_all();
    let item = |label: &str, engine: &str| {
        let item = gio::MenuItem::new(Some(label), None);
        item.set_action_and_target_value(Some("app.engine"), Some(&engine.to_variant()));
        item
    };
    engines.append_item(&item("On this machine", LOCAL));
    for (label, engine) in others {
        engines.append_item(&item(label, engine));
    }
}
