//! The program's menu, at the end of the top bar: what is not about the
//! frequency under the pointer (that is the display's own menu) and has
//! no control of its own.

use gtk::gio;

/// Builds the menu. Its items are actions, so the keys bound to them
/// anywhere in the window are shown by GTK itself.
pub fn build() -> gio::Menu {
    let menu = gio::Menu::new();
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
    menu
}
