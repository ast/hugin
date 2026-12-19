//! What the client remembers between runs, kept in a TOML file in the
//! user's configuration directory.

use crate::annotation_settings::AnnotationSettings;
use crate::display_settings::DisplaySettings;
use crate::panel_settings::PanelSettings;
use gtk::glib;
use hugin_types::Location;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// The settings panel is showing.
    pub panel_revealed: bool,
    /// How wide it is and which of its sections are open.
    pub panel: PanelSettings,
    /// The levels in `display` have been fitted to a receiver or chosen by
    /// the user. Until then they are fitted to the first signal seen.
    pub levels_chosen: bool,
    pub display: DisplaySettings,
    /// What of the band plan is shown, and for which region.
    pub annotations: AnnotationSettings,
    /// Fetch the season's broadcast schedules (EiBi) when those at hand
    /// are missing or more than a week old, and the space weather (NOAA)
    /// every half hour.
    pub fetch: bool,
    /// Where the receiver is, when that is not what its engine says:
    /// `location = { lat_deg = 57.71, lon_deg = 11.97 }`.
    pub location: Option<Location>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            panel_revealed: true,
            panel: PanelSettings::default(),
            levels_chosen: false,
            display: DisplaySettings::default(),
            annotations: AnnotationSettings::default(),
            fetch: true,
            location: None,
        }
    }
}

impl Settings {
    /// Where the settings of this user are kept.
    pub fn path() -> PathBuf {
        glib::user_config_dir().join("hugin").join("gtk.toml")
    }

    /// Reads the settings from `path`. A missing file gives the defaults,
    /// and so does one that cannot be understood, after saying so.
    pub fn load(path: &Path) -> Settings {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Settings::default(),
            Err(err) => {
                eprintln!("hugin-gtk: cannot read {}: {err}", path.display());
                return Settings::default();
            }
        };
        match toml::from_str::<Settings>(&text) {
            Ok(mut settings) => {
                settings.display = settings.display.normalized();
                settings.panel = settings.panel.normalized();
                settings.annotations = settings.annotations.normalized();
                settings
            }
            Err(err) => {
                eprintln!("hugin-gtk: ignoring {}: {err}", path.display());
                Settings::default()
            }
        }
    }

    /// Writes the settings to `path`, creating its directory if needed.
    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        if let Some(directory) = path.parent() {
            std::fs::create_dir_all(directory)?;
        }
        std::fs::write(path, toml::to_string_pretty(self)?)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_a_round_trip() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("nested").join("gtk.toml");
        let settings = Settings {
            panel_revealed: false,
            panel: PanelSettings {
                width: 400,
                conditions: false,
                ..PanelSettings::default()
            },
            levels_chosen: true,
            display: DisplaySettings {
                spectrum_ref_db: -35.0,
                spectrum_range_db: 80.0,
                waterfall_min_db: -120.0,
                waterfall_max_db: -60.0,
                split: 0.45,
                decay_db_per_s: 0.0,
                palette: crate::palette::Palette::Amber,
                peak_hold: true,
            },
            annotations: AnnotationSettings {
                bands: false,
                labels: true,
                region: 2,
            },
            fetch: false,
            location: Location::new(57.71, 11.97),
        };
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path), settings);
    }

    #[test]
    fn a_missing_or_broken_file_gives_the_defaults() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("gtk.toml");
        assert_eq!(Settings::load(&path), Settings::default());
        std::fs::write(&path, "display = 7").unwrap();
        assert_eq!(Settings::load(&path), Settings::default());
    }

    #[test]
    fn missing_keys_keep_their_defaults() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("gtk.toml");
        std::fs::write(&path, "[display]\nsplit = 0.6\n").unwrap();
        let settings = Settings::load(&path);
        assert_eq!(settings.display.split, 0.6);
        assert_eq!(settings.display.spectrum_ref_db, -20.0);
        assert!(settings.panel_revealed);
        assert!(!settings.levels_chosen);
    }
}
