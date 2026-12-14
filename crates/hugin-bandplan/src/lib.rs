//! What is known about frequencies: bands, their segments, and labelled
//! stations, read from TOML files. Built-in files are laid under the
//! user's own in `~/.config/hugin/bandplan.d/` and the bookmarks the
//! program keeps in `~/.config/hugin/bookmarks.toml`.
//!
//! Nothing here knows of the engine or of a display.

mod band;
mod bookmarks;
mod builtin;
pub mod eibi;
mod kind;
pub mod ncdxf;
mod plan;
mod plan_file;
mod schedule;
mod seen_log;
mod segment;
mod station;
mod utc_time;

use std::path::PathBuf;

pub use band::Band;
pub use bookmarks::Bookmarks;
pub use builtin::BUILTIN;
pub use kind::Kind;
pub use plan::Plan;
pub use plan_file::PlanFile;
pub use schedule::Schedule;
pub use seen_log::SeenLog;
pub use segment::Segment;
pub use station::Station;
pub use utc_time::UtcTime;

/// The directory of the user's own band plan files, inside `config_dir`.
pub const USER_DIR: &str = "bandplan.d";

/// The file of bookmarks, inside `config_dir`.
pub const BOOKMARKS_FILE: &str = "bookmarks.toml";

/// The directory of fetched EiBi schedule files, inside `cache_dir`.
pub const EIBI_DIR: &str = "eibi";

/// Where what Hugin has fetched is kept: `$XDG_CACHE_HOME/hugin`, or
/// `~/.cache/hugin`. Anything in it may be thrown away.
pub fn cache_dir() -> PathBuf {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".cache")
        });
    base.join("hugin")
}

/// The log of where signals have been seen, inside `data_dir`.
pub const SEEN_FILE: &str = "seen.toml";

/// Where what Hugin has gathered itself is kept: `$XDG_DATA_HOME/hugin`,
/// or `~/.local/share/hugin`.
pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
                .join(".local")
                .join("share")
        });
    base.join("hugin")
}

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
