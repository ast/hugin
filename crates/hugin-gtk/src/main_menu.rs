//! The program's menu, at the end of the top bar: what is not about the
//! frequency under the pointer (that is the display's own menu) and has
//! no control of its own.

use gtk::gio;
use gtk::prelude::*;
use hugin_client::FoundEngine;
use hugin_net::KnownEngines;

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

/// The engines to list beside the one on this machine, as `set_engines`
/// takes them: those `found` on the local network, by their names, and
/// those met before (`known`, as `KnownEngines::hosts` gives them) that
/// are not among the found.
pub fn listed(known: &[String], found: &[FoundEngine]) -> Vec<(String, String)> {
    let mut engines: Vec<(String, String)> = found
        .iter()
        .map(|engine| (engine.name.clone(), engine.name.clone()))
        .collect();
    engines.sort();
    for addr in known {
        // One remembered by its name is asked for by it.
        if let Some(name) = KnownEngines::name_of(addr) {
            if !found
                .iter()
                .any(|engine| engine.name.eq_ignore_ascii_case(name))
            {
                engines.push((name.to_string(), name.to_string()));
            }
            continue;
        }
        let endpoint = format!("quic:{addr}");
        // One that is found is listed by its name alone.
        if !found
            .iter()
            .any(|engine| engine.endpoint.to_string() == endpoint)
        {
            engines.push((addr.clone(), endpoint));
        }
    }
    engines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(name: &str, addr: &str) -> FoundEngine {
        FoundEngine {
            name: name.to_string(),
            endpoint: format!("quic:{addr}").parse().unwrap(),
            proto: None,
            fingerprint: None,
        }
    }

    #[test]
    fn an_engine_found_and_met_before_is_listed_once_by_its_name() {
        let known = [
            "10.0.0.2:7373".to_string(),
            "10.0.0.9:7373".to_string(),
            KnownEngines::name_label("Shack"),
            KnownEngines::name_label("attic"),
        ];
        let found = [
            found("shack", "10.0.0.2:7373"),
            found("Barn", "10.0.0.3:7373"),
        ];
        let pair = |shown: &str, asked: &str| (shown.to_string(), asked.to_string());
        assert_eq!(
            listed(&known, &found),
            [
                pair("Barn", "Barn"),
                pair("shack", "shack"),
                pair("10.0.0.9:7373", "quic:10.0.0.9:7373"),
                pair("attic", "attic"),
            ]
        );
    }
}
