//! What is known about frequencies: bands, their segments, and labelled
//! stations, read from TOML files. Built-in files are laid under the
//! user's own in `~/.config/hugin/bandplan.d/` and the bookmarks the
//! program keeps in `~/.config/hugin/bookmarks.toml`.
//!
//! Nothing here knows of the engine or of a display.

mod band;
mod bookmarks;
mod builtin;
mod kind;
mod plan;
mod plan_file;
mod segment;
mod station;

use std::path::PathBuf;

pub use band::Band;
pub use bookmarks::Bookmarks;
pub use builtin::BUILTIN;
pub use kind::Kind;
pub use plan::Plan;
pub use plan_file::PlanFile;
pub use segment::Segment;
pub use station::Station;

/// The directory of the user's own band plan files, inside `config_dir`.
pub const USER_DIR: &str = "bandplan.d";

/// The file of bookmarks, inside `config_dir`.
pub const BOOKMARKS_FILE: &str = "bookmarks.toml";

/// Hugin's configuration directory: `$XDG_CONFIG_HOME/hugin`, or
/// `~/.config/hugin`. The same place the GTK client finds through GLib.
pub fn config_dir() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config")
        });
    base.join("hugin")
}
