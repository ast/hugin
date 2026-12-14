//! Which keys do what: a set the program starts with, and the user's own in
//! `keys.toml` beside the settings file. That file is the user's alone: it
//! is read at start and never written.
//!
//! ```toml
//! # While the display has the keyboard.
//! [display]
//! "<Shift>Right" = "app.tune-step(10)"
//! "w" = "app.channel-param-step(('high_cut', 1))"
//! "u" = ""                                 # no longer bound
//!
//! # Wherever the keyboard is in the window.
//! [anywhere]
//! "F5" = "app.fit-levels"
//! ```

use crate::actions::{self, Act, State};
use gtk::{gio, glib};
use std::path::{Path, PathBuf};

/// Where a key does its thing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// While the display has the keyboard: for plain keys, which elsewhere
    /// are for typing numbers and moving about in controls.
    Display,
    /// Wherever the keyboard is in the window.
    Anywhere,
}

/// A key, as GTK writes accelerators (`<Shift>Right`, `u`, `F9`), and the
/// action it activates, as GTK writes detailed action names
/// (`app.tune-step(10)`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Binding {
    pub accel: String,
    pub action: String,
    pub scope: Scope,
}

const DISPLAY: &[(&str, &str)] = &[
    ("Right", "app.tune-step(100)"),
    ("Left", "app.tune-step(-100)"),
    ("<Shift>Right", "app.tune-step(10)"),
    ("<Shift>Left", "app.tune-step(-10)"),
    ("<Control>Right", "app.tune-step(1000)"),
    ("<Control>Left", "app.tune-step(-1000)"),
    ("Page_Up", "app.tune-step(5000)"),
    ("Page_Down", "app.tune-step(-5000)"),
    ("Up", "app.preset-wider"),
    ("Down", "app.preset-narrower"),
    ("bracketright", "app.preset-wider"),
    ("bracketleft", "app.preset-narrower"),
    ("u", "app.mode('usb')"),
    ("l", "app.mode('lsb')"),
    ("a", "app.mode('am')"),
    ("c", "app.mode('cw')"),
    ("plus", "app.zoom-in"),
    ("equal", "app.zoom-in"),
    ("KP_Add", "app.zoom-in"),
    ("minus", "app.zoom-out"),
    ("KP_Subtract", "app.zoom-out"),
    ("0", "app.view-all"),
    ("Home", "app.view-channel"),
    ("t", "app.tune-here"),
    ("f", "app.fit-levels"),
    ("m", "app.mute"),
    ("b", "app.bands"),
    ("n", "app.labels"),
    ("s", "app.signals"),
    ("i", "app.identify"),
    ("k", "app.signal-step(1)"),
    ("j", "app.signal-step(-1)"),
    ("<Shift>k", "app.unknown-step(1)"),
    ("<Shift>j", "app.unknown-step(-1)"),
    ("period", "app.station-step(1)"),
    ("comma", "app.station-step(-1)"),
    ("greater", "app.band-step(1)"),
    ("less", "app.band-step(-1)"),
    ("<Control>d", "app.bookmark-add('')"),
    ("Menu", "app.menu"),
    ("<Shift>F10", "app.menu"),
];

const ANYWHERE: &[(&str, &str)] = &[
    ("F9", "app.panel"),
    ("<Alt>Up", "app.volume-step(5)"),
    ("<Alt>Down", "app.volume-step(-5)"),
    ("<Control>q", "app.quit"),
    ("Escape", "app.focus-display"),
];

/// The bindings the program starts with.
pub fn defaults() -> Vec<Binding> {
    let of = |table: &[(&str, &str)], scope| {
        table
            .iter()
            .map(move |&(accel, action)| Binding {
                accel: accel.to_string(),
                action: action.to_string(),
                scope,
            })
            .collect::<Vec<_>>()
    };
    let mut all = of(DISPLAY, Scope::Display);
    all.extend(of(ANYWHERE, Scope::Anywhere));
    all
}

/// The action a detailed name like `app.tune-step(10)` stands for: its name
/// without the `app.` and its target. Or what is wrong with it.
pub fn parse_action(detailed: &str) -> Result<(String, Option<glib::Variant>), String> {
    let (full, target) = gio::Action::parse_detailed_name(detailed)
        .map_err(|err| format!("'{detailed}' is not an action: {}", err.message()))?;
    let name = full
        .strip_prefix("app.")
        .ok_or_else(|| format!("'{detailed}': actions are written app.NAME"))?;
    let spec = actions::find(name).ok_or_else(|| format!("there is no action '{name}'"))?;
    let fits = match spec.state {
        // A switch is switched by naming it; its position is not given.
        State::Switch => target.is_none(),
        _ => Act::parse(name, target.as_ref()).is_some(),
    };
    if !fits {
        return Err(match spec.param.example() {
            "" => format!("'{name}' takes nothing"),
            example => format!("'{name}' is written like app.{name}{example}"),
        });
    }
    Ok((name.to_string(), target))
}

/// Keys are the same key however their modifiers are capitalised.
fn same_key(a: &str, b: &str) -> bool {
    let plain = |accel: &str| {
        accel
            .to_lowercase()
            .replace("<ctrl>", "<control>")
            .replace("<primary>", "<control>")
    };
    plain(a) == plain(b)
}

/// The defaults with the user's `keys.toml` (its text) laid over them, and
/// what was wrong in that file, if anything.
pub fn merged(mut bindings: Vec<Binding>, text: &str) -> (Vec<Binding>, Vec<String>) {
    let mut problems = Vec::new();
    let file: toml::Table = match text.parse() {
        Ok(file) => file,
        Err(err) => return (bindings, vec![err.to_string()]),
    };
    for (table, entries) in &file {
        let scope = match table.as_str() {
            "display" => Scope::Display,
            "anywhere" => Scope::Anywhere,
            other => {
                problems.push(format!(
                    "[{other}]: the tables are [display] and [anywhere]"
                ));
                continue;
            }
        };
        let Some(entries) = entries.as_table() else {
            problems.push(format!("{table} must be a table of key = \"action\""));
            continue;
        };
        for (accel, action) in entries {
            let Some(action) = action.as_str() else {
                problems.push(format!("{accel}: the action must be in quotes"));
                continue;
            };
            if !action.is_empty()
                && let Err(problem) = parse_action(action)
            {
                problems.push(format!("{accel}: {problem}"));
                continue;
            }
            // A key does one thing: whatever it did before, it no longer
            // does.
            bindings.retain(|binding| !same_key(&binding.accel, accel));
            if !action.is_empty() {
                bindings.push(Binding {
                    accel: accel.clone(),
                    action: action.to_string(),
                    scope,
                });
            }
        }
    }
    (bindings, problems)
}

/// Where the user's bindings are kept.
pub fn path() -> PathBuf {
    glib::user_config_dir().join("hugin").join("keys.toml")
}

/// The bindings to use: the defaults, with the user's file at `path` laid
/// over them if there is one. Problems with the file are returned to be
/// shown; what is right in it is still used.
pub fn load(path: &Path) -> (Vec<Binding>, Vec<String>) {
    match std::fs::read_to_string(path) {
        Ok(text) => {
            let (bindings, problems) = merged(defaults(), &text);
            let problems = problems
                .into_iter()
                .map(|problem| format!("{}: {problem}", path.display()))
                .collect();
            (bindings, problems)
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => (defaults(), Vec::new()),
        Err(err) => (
            defaults(),
            vec![format!("cannot read {}: {err}", path.display())],
        ),
    }
}

/// Every action with what it takes and the keys bound to it, as text for
/// the terminal.
pub fn listing(bindings: &[Binding]) -> String {
    let mut out = String::from(
        "Actions of hugin-gtk. In a key binding or a menu they are written with the\n\
         prefix app., and what they take in brackets, as shown.\n\n",
    );
    for spec in actions::ACTIONS {
        let written = format!("app.{}{}", spec.name, spec.param.example());
        out.push_str(&format!("{written:<46} {}\n", spec.about));
        for binding in bindings {
            let bound_to_this =
                parse_action(&binding.action).is_ok_and(|(name, _)| name == spec.name);
            if bound_to_this {
                let place = match binding.scope {
                    Scope::Display => "on the display",
                    Scope::Anywhere => "anywhere",
                };
                out.push_str(&format!(
                    "    {:<18} {}   ({place})\n",
                    binding.accel, binding.action
                ));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bound<'a>(bindings: &'a [Binding], accel: &str) -> Option<&'a Binding> {
        bindings.iter().find(|binding| binding.accel == accel)
    }

    #[test]
    fn every_default_names_an_action_that_takes_what_it_is_given() {
        let all = defaults();
        for binding in &all {
            assert!(
                parse_action(&binding.action).is_ok(),
                "{} = {}: {:?}",
                binding.accel,
                binding.action,
                parse_action(&binding.action)
            );
        }
        // No key twice.
        for (index, binding) in all.iter().enumerate() {
            assert!(
                all[..index]
                    .iter()
                    .all(|other| !same_key(&other.accel, &binding.accel)),
                "{} is bound twice",
                binding.accel
            );
        }
    }

    #[test]
    fn actions_are_checked() {
        assert_eq!(
            parse_action("app.tune-step(-100)").map(|(name, _)| name),
            Ok("tune-step".to_string())
        );
        assert!(parse_action("app.channel-param-step(('high_cut', 1))").is_ok());
        assert!(parse_action("app.panel").is_ok());
        // Wrong in every way there is.
        for wrong in [
            "app.fly",
            "tune-step(10)",
            "win.tune-step(10)",
            "app.tune-step",
            "app.tune-step('far')",
            "app.quit(1)",
            "app.panel(true)",
            "app.tune-step(",
        ] {
            assert!(parse_action(wrong).is_err(), "{wrong}");
        }
        let advice = parse_action("app.tune-step").unwrap_err();
        assert!(advice.contains("app.tune-step(-100)"), "{advice}");
    }

    #[test]
    fn the_users_file_adds_replaces_and_removes() {
        let text = r#"
            [display]
            "w" = "app.channel-param-step(('high_cut', 1))"
            "<shift>right" = "app.tune-step(25)"
            "u" = ""

            [anywhere]
            "f" = "app.fit-levels"
        "#;
        let (bindings, problems) = merged(defaults(), text);
        assert_eq!(problems, Vec::<String>::new());
        assert_eq!(bound(&bindings, "w").unwrap().scope, Scope::Display);
        // Replaced, however it was capitalised; the old one is gone.
        assert_eq!(
            bound(&bindings, "<shift>right").unwrap().action,
            "app.tune-step(25)"
        );
        assert_eq!(bound(&bindings, "<Shift>Right"), None);
        assert_eq!(bound(&bindings, "u"), None);
        // Moved from the display to anywhere: there is still only one.
        let f: Vec<&Binding> = bindings.iter().filter(|b| b.accel == "f").collect();
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].scope, Scope::Anywhere);
        // The rest is as it was.
        assert_eq!(bound(&bindings, "l").unwrap().action, "app.mode('lsb')");
    }

    #[test]
    fn what_is_wrong_in_the_file_is_said_and_the_rest_used() {
        let text = r#"
            [display]
            "x" = "app.fly"
            "y" = 7
            "z" = "app.view-all"

            [elsewhere]
            "q" = "app.quit"
        "#;
        let (bindings, problems) = merged(defaults(), text);
        assert_eq!(problems.len(), 3, "{problems:?}");
        assert!(problems.iter().any(|p| p.contains("no action 'fly'")));
        assert!(problems.iter().any(|p| p.contains("[elsewhere]")));
        assert_eq!(bound(&bindings, "x"), None);
        assert_eq!(bound(&bindings, "z").unwrap().action, "app.view-all");

        // A file that is not TOML at all leaves the defaults.
        let (bindings, problems) = merged(defaults(), "[display\n");
        assert_eq!(bindings, defaults());
        assert_eq!(problems.len(), 1);
    }

    #[test]
    fn a_missing_file_gives_the_defaults() {
        let directory = tempfile::tempdir().unwrap();
        let (bindings, problems) = load(&directory.path().join("keys.toml"));
        assert_eq!(bindings, defaults());
        assert!(problems.is_empty());
    }

    #[test]
    fn the_listing_names_every_action_and_its_keys() {
        let listing = listing(&defaults());
        for spec in actions::ACTIONS {
            assert!(
                listing.contains(&format!("app.{}", spec.name)),
                "{}",
                spec.name
            );
        }
        assert!(listing.contains("<Shift>Right"));
        assert!(listing.contains("on the display"));
    }
}
