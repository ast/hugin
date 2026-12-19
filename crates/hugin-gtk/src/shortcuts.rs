//! The window that says which keys do what: made from the bindings in
//! use, the program's own and the user's, so it is never out of date.

use crate::actions;
use crate::keys::{self, Binding, Scope};
use crate::style::legend;
use crate::theme::{GAP, GAP_WIDE, MARGIN};
use gtk::prelude::*;
use gtk::{gdk, glib};

/// The keys that do one thing, and what that is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyRow {
    /// As GTK writes accelerators: `<Shift>Right`.
    pub keys: Vec<String>,
    pub what: String,
}

/// What a detailed action like `app.tune-step(100)` does, in words, with
/// what it is given; `None` if it is not an action.
fn what(action: &str) -> Option<String> {
    let (name, target) = keys::parse_action(action).ok()?;
    let about = actions::find(&name)?.about;
    Some(match target {
        Some(target) => format!("{about}: {}", target.print(false)),
        None => about.to_string(),
    })
}

/// The bindings of a scope as rows, keys that do the same thing together,
/// in the order they were bound.
pub fn rows(bindings: &[Binding], scope: Scope) -> Vec<KeyRow> {
    let mut rows: Vec<(String, KeyRow)> = Vec::new();
    for binding in bindings.iter().filter(|binding| binding.scope == scope) {
        let Some(what) = what(&binding.action) else {
            continue;
        };
        match rows
            .iter_mut()
            .find(|(action, _)| *action == binding.action)
        {
            Some((_, row)) => row.keys.push(binding.accel.clone()),
            None => rows.push((
                binding.action.clone(),
                KeyRow {
                    keys: vec![binding.accel.clone()],
                    what,
                },
            )),
        }
    }
    rows.into_iter().map(|(_, row)| row).collect()
}

/// A key as it is printed on the keyboard, where GTK knows.
fn key_label(accel: &str) -> String {
    gtk::accelerator_parse(accel).map_or_else(
        || accel.to_string(),
        |(key, modifiers)| gtk::accelerator_get_label(key, modifiers).to_string(),
    )
}

/// The rows of one scope under a heading.
fn group(title: &str, rows: &[KeyRow]) -> gtk::Box {
    let grid = gtk::Grid::new();
    grid.set_row_spacing(GAP as u32);
    grid.set_column_spacing(GAP_WIDE as u32);
    for (line, row) in rows.iter().enumerate() {
        let keys = gtk::Box::new(gtk::Orientation::Horizontal, GAP);
        keys.set_halign(gtk::Align::End);
        for accel in &row.keys {
            let key = gtk::Label::new(Some(&key_label(accel)));
            key.add_css_class("key");
            keys.append(&key);
        }
        let what = gtk::Label::new(Some(&row.what));
        what.set_xalign(0.0);
        what.set_wrap(true);
        what.set_hexpand(true);
        grid.attach(&keys, 0, line as i32, 1, 1);
        grid.attach(&what, 1, line as i32, 1, 1);
    }
    let group = gtk::Box::new(gtk::Orientation::Vertical, GAP);
    group.append(&legend(title));
    group.append(&grid);
    group
}

/// Shows the keys in a window over `parent`, and returns that window.
pub fn show(parent: &impl IsA<gtk::Window>, bindings: &[Binding]) -> gtk::Window {
    let content = gtk::Box::new(gtk::Orientation::Vertical, GAP_WIDE * 2);
    content.set_margin_start(MARGIN * 2);
    content.set_margin_end(MARGIN * 2);
    content.set_margin_top(MARGIN * 2);
    content.set_margin_bottom(MARGIN * 2);
    content.append(&group(
        "While the display has the keyboard",
        &rows(bindings, Scope::Display),
    ));
    content.append(&group(
        "Anywhere in the window",
        &rows(bindings, Scope::Anywhere),
    ));
    let note = gtk::Label::new(Some(
        "Keys of your own go in keys.toml beside the settings; \
         hugin-gtk --list-actions lists everything that can be bound.",
    ));
    note.set_xalign(0.0);
    note.set_wrap(true);
    note.add_css_class("dim-label");
    content.append(&note);

    let scroller = gtk::ScrolledWindow::new();
    scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    scroller.set_child(Some(&content));
    let window = gtk::Window::builder()
        .title("Keyboard shortcuts")
        .transient_for(parent)
        .destroy_with_parent(true)
        .default_width(620)
        .default_height(640)
        .child(&scroller)
        .build();
    // Escape puts it away.
    let keys = gtk::EventControllerKey::new();
    keys.connect_key_pressed(glib::clone!(
        #[weak]
        window,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, key, _, _| {
            if key == gdk::Key::Escape {
                window.close();
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        }
    ));
    window.add_controller(keys);
    window.present();
    window
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_that_do_the_same_stand_together() {
        let display = rows(&keys::defaults(), Scope::Display);
        let zoom_in = display
            .iter()
            .find(|row| row.keys.contains(&"plus".to_string()))
            .unwrap();
        assert_eq!(zoom_in.keys, ["plus", "equal", "KP_Add"]);
        // What an action is given is told with it.
        let fine = display
            .iter()
            .find(|row| row.keys == ["<Shift>Right"])
            .unwrap();
        assert!(fine.what.ends_with(": 10"), "{}", fine.what);
        // The scopes are kept apart.
        let anywhere = rows(&keys::defaults(), Scope::Anywhere);
        assert!(anywhere.iter().any(|row| row.keys == ["F9"]));
        assert!(!display.iter().any(|row| row.keys == ["F9"]));
    }

    #[test]
    fn what_is_not_an_action_is_left_out() {
        let broken = [Binding {
            accel: "x".into(),
            action: "app.no-such-thing".into(),
            scope: Scope::Display,
        }];
        assert!(rows(&broken, Scope::Display).is_empty());
    }
}
