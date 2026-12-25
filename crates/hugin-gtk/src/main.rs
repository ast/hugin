//! The Hugin GTK4 client: spectrum and waterfall of the engine's receiver,
//! with one receive channel to listen on.

mod about;
mod actions;
mod annotation_settings;
mod args;
mod context_menu;
mod data_note;
mod display_settings;
mod edit;
mod format;
mod frequency_display;
mod keys;
mod level_meter;
mod main_menu;
mod net;
mod notice;
mod palette;
mod panel_settings;
mod param_group;
mod param_step;
mod passband_edit;
mod retune;
mod session;
mod settings;
mod shortcuts;
mod side_panel;
mod spectrum_view;
mod status;
mod status_bar;
mod style;
mod theme;
mod top_bar;
mod window;

use args::Args;
use clap::Parser;
use gtk::prelude::*;
use gtk::{gio, glib};
use window::Window;

/// An instrument display is dark whatever the desktop theme is.
fn prefer_dark() {
    let Some(settings) = gtk::Settings::default() else {
        return;
    };
    // GTK 4.20 replaced the boolean setting with a colour-scheme one and
    // warns about the old name; use whichever this GTK has.
    const SCHEME: &str = "gtk-interface-color-scheme";
    let scheme = settings.find_property(SCHEME).and_then(|property| {
        glib::EnumClass::with_type(property.value_type())?.to_value_by_nick("dark")
    });
    match scheme {
        Some(dark) => settings.set_property_from_value(SCHEME, &dark),
        None => settings.set_gtk_application_prefer_dark_theme(true),
    }
}

/// Lets what the display server's library has to say be seen.
///
/// When the compositor ends the connection over a protocol error, the only
/// description of what went wrong is a message that GDK passes on at debug
/// level, which is normally not shown. Without it all that is left is
/// "Error 71 (Protocol error) dispatching to Wayland display".
fn show_display_errors() {
    glib::log_set_handler(
        Some("Gdk"),
        glib::LogLevels::LEVEL_DEBUG,
        false,
        false,
        |_, _, message| eprintln!("hugin-gtk: display: {message}"),
    );
}

/// Has GTK draw the window with OpenGL, unless the user chose a renderer.
///
/// GTK would pick Vulkan where it can. The spectrum is drawn with OpenGL,
/// so under Vulkan every frame of it is handed from one to the other; and
/// the buffers the Vulkan driver makes for the window and its tooltips and
/// pop-ups have been refused by the compositor ("invalid buffer stride or
/// height"), which ends the program. With one API for everything there is
/// neither.
fn prefer_gl_renderer() {
    const RENDERER: &str = "GSK_RENDERER";
    if std::env::var_os(RENDERER).is_none() {
        // SAFETY: called first thing in `main`, before any other thread
        // exists that could read the environment at the same time.
        unsafe { std::env::set_var(RENDERER, "gl") };
    }
}

/// The name scripts reach this program by on the session bus.
fn application_id(instance: Option<&str>) -> Result<String, String> {
    const BASE: &str = "se.hugin.Gtk";
    let id = match instance {
        None => BASE.to_string(),
        Some(name) => format!("{BASE}.{name}"),
    };
    if gio::Application::id_is_valid(&id) {
        Ok(id)
    } else {
        Err(format!(
            "'{}' cannot be an instance name: use letters, digits and underscores, \
             starting with a letter",
            instance.unwrap_or_default()
        ))
    }
}

fn main() -> glib::ExitCode {
    prefer_gl_renderer();
    let args = Args::parse();
    if args.list_actions {
        let (bindings, problems) = keys::load(&keys::path());
        for problem in problems {
            eprintln!("hugin-gtk: {problem}");
        }
        print!("{}", keys::listing(&bindings));
        return glib::ExitCode::SUCCESS;
    }
    show_display_errors();

    let id = match application_id(args.instance.as_deref()) {
        Ok(id) => id,
        Err(problem) => {
            eprintln!("hugin-gtk: {problem}");
            return glib::ExitCode::FAILURE;
        }
    };
    // One program per name: that is what lets scripts reach its actions
    // over D-Bus, as `gapplication action se.hugin.Gtk ...`.
    let mut app = gtk::Application::builder().application_id(&id).build();
    match app.register(gio::Cancellable::NONE) {
        Ok(()) if app.is_remote() => {
            eprintln!(
                "hugin-gtk: already running as {id}; bringing up its window. \
                 For a second one use --instance NAME."
            );
            app.activate();
            return glib::ExitCode::SUCCESS;
        }
        Ok(()) => {}
        // Without a session bus there is nobody to be reached by.
        Err(reason) => {
            eprintln!("hugin-gtk: not reachable by scripts: {reason}");
            app = gtk::Application::builder()
                .application_id(&id)
                .flags(gio::ApplicationFlags::NON_UNIQUE)
                .build();
        }
    }

    app.connect_activate(move |app| {
        // Started again: the window that is there comes forward.
        if let Some(window) = app.active_window() {
            window.present();
            return;
        }
        prefer_dark();
        style::install();
        // The icon an installed program has under its name.
        gtk::Window::set_default_icon_name("se.hugin.Gtk");
        Window::open(app, args.clone());
    });
    // The command line has been handled above; GTK gets none of it.
    app.run_with_args::<&str>(&[])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instances_have_names_of_their_own() {
        assert_eq!(application_id(None).as_deref(), Ok("se.hugin.Gtk"));
        assert_eq!(
            application_id(Some("roof")).as_deref(),
            Ok("se.hugin.Gtk.roof")
        );
        assert!(application_id(Some("on the roof")).is_err());
        assert!(application_id(Some("")).is_err());
    }
}
