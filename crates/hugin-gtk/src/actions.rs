//! Everything the program can be told to do, as GTK actions on the
//! application: `app.tune-step`, `app.mode`, and so on.
//!
//! A menu item, a key binding and a call over D-Bus all just name one of
//! these, so nothing has to be written three times, and whatever a menu can
//! do a key or a script can do too. The list is in `act.rs`; what each does
//! is in `Window::perform`.

mod act;
mod param;

pub use act::{ACTIONS, Act, State, find};
pub use param::Param;

use gtk::gio;
use gtk::glib::prelude::*;
use gtk::prelude::*;
use std::collections::HashMap;

/// What the actions have to show of the program's state: which choices are
/// made, which switches are on, and what there is to act on.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ActionStatus {
    /// Id of the demodulator in use, or empty.
    pub mode: String,
    /// Label of the filter preset in use, or empty.
    pub preset: String,
    pub decay: f64,
    /// The waterfall's palette by the name the `palette` action takes.
    pub palette: String,
    /// The engine connected to or waited for, as the `engine` action
    /// takes it.
    pub engine: String,
    pub peak_hold: bool,
    /// The FFT window by the name the `window` action takes.
    pub window: String,
    pub panel: bool,
    pub streaming: bool,
    pub muted: bool,
    /// The band strip and the station names are shown.
    pub bands: bool,
    pub labels: bool,
    pub has_channel: bool,
    pub has_device: bool,
}

/// Actions that need a channel to act on.
const NEED_CHANNEL: &[&str] = &[
    "bookmark-add",
    "bookmark-remove",
    "tune-step",
    "center-on-channel",
    "view-channel",
    "preset",
    "preset-wider",
    "preset-narrower",
    "channel-param",
    "channel-param-step",
];

/// Actions that need an open receiver.
const NEED_DEVICE: &[&str] = &[
    "band-at",
    "band-step",
    "station-step",
    "tune",
    "tune-here",
    "center",
    "center-here",
    "stream",
    "sample-rate",
    "device-param",
    "device-param-step",
];

pub struct Actions {
    by_name: HashMap<&'static str, gio::SimpleAction>,
}

impl Actions {
    /// Adds every action to `app`. `perform` is called with what an
    /// activation asks for.
    pub fn install(app: &gtk::Application, perform: impl Fn(Act) + Clone + 'static) -> Actions {
        let mut by_name = HashMap::new();
        for spec in ACTIONS {
            let name = spec.name;
            let run = perform.clone();
            let carry_out = move |value: Option<&gtk::glib::Variant>| {
                if let Some(act) = Act::parse(name, value) {
                    run(act);
                }
            };
            let action = match spec.state {
                State::None => {
                    let action = gio::SimpleAction::new(name, spec.param.variant_type());
                    action.connect_activate(move |_, value| carry_out(value));
                    action
                }
                // Activating a stateful action asks for a new state: the
                // other position of a switch, or the value given. The state
                // itself is set by `sync`, once the change has been made.
                State::Switch => {
                    let action = gio::SimpleAction::new_stateful(name, None, &false.to_variant());
                    action.connect_change_state(move |_, value| carry_out(value));
                    action
                }
                State::Choice => {
                    let initial = match spec.param {
                        Param::Float => 0.0f64.to_variant(),
                        _ => "".to_variant(),
                    };
                    let action =
                        gio::SimpleAction::new_stateful(name, spec.param.variant_type(), &initial);
                    action.connect_change_state(move |_, value| carry_out(value));
                    action
                }
            };
            app.add_action(&action);
            by_name.insert(name, action);
        }
        Actions { by_name }
    }

    /// Shows the program's state in the actions.
    pub fn sync(&self, status: &ActionStatus) {
        let set = |name: &str, state: gtk::glib::Variant| {
            if let Some(action) = self.by_name.get(name)
                && action.state().as_ref() != Some(&state)
            {
                action.set_state(&state);
            }
        };
        set("mode", status.mode.to_variant());
        set("preset", status.preset.to_variant());
        set("decay", status.decay.to_variant());
        set("palette", status.palette.to_variant());
        set("engine", status.engine.to_variant());
        set("peak-hold", status.peak_hold.to_variant());
        set("window", status.window.to_variant());
        set("panel", status.panel.to_variant());
        set("stream", status.streaming.to_variant());
        set("mute", status.muted.to_variant());
        set("bands", status.bands.to_variant());
        set("labels", status.labels.to_variant());
        for (names, enabled) in [
            (NEED_CHANNEL, status.has_channel),
            (NEED_DEVICE, status.has_device),
        ] {
            for name in names.iter().copied() {
                if let Some(action) = self.by_name.get(name) {
                    action.set_enabled(enabled);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_needs_something_is_an_action() {
        for name in NEED_CHANNEL.iter().chain(NEED_DEVICE) {
            assert!(find(name).is_some(), "{name}");
        }
    }
}
