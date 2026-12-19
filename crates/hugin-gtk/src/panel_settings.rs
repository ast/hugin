use serde::{Deserialize, Serialize};

/// How the settings panel is laid out: how wide it is and which of its
/// sections are open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PanelSettings {
    /// Width in pixels.
    pub width: i32,
    pub channel: bool,
    pub plan: bool,
    pub conditions: bool,
    pub receiver: bool,
    pub display: bool,
}

impl PanelSettings {
    /// Narrower than this the rows no longer hold their names.
    pub const MIN_WIDTH: i32 = 280;
    /// Wider than this is room taken from the display for nothing.
    pub const MAX_WIDTH: i32 = 640;

    /// The same with the width within what the panel can be.
    pub fn normalized(mut self) -> PanelSettings {
        self.width = self.width.clamp(Self::MIN_WIDTH, Self::MAX_WIDTH);
        self
    }

    /// Whether each section is open, in the order they are shown.
    pub fn open(&self) -> [bool; 5] {
        [
            self.channel,
            self.plan,
            self.conditions,
            self.receiver,
            self.display,
        ]
    }

    /// The same with the sections open as told, in the order they are
    /// shown.
    pub fn with_open(mut self, open: [bool; 5]) -> PanelSettings {
        [
            self.channel,
            self.plan,
            self.conditions,
            self.receiver,
            self.display,
        ] = open;
        self
    }
}

impl Default for PanelSettings {
    fn default() -> Self {
        PanelSettings {
            width: 330,
            channel: true,
            plan: true,
            conditions: true,
            receiver: true,
            display: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_width_is_kept_within_bounds() {
        let narrow = PanelSettings {
            width: 10,
            ..PanelSettings::default()
        };
        assert_eq!(narrow.normalized().width, PanelSettings::MIN_WIDTH);
        let wide = PanelSettings {
            width: 5000,
            ..PanelSettings::default()
        };
        assert_eq!(wide.normalized().width, PanelSettings::MAX_WIDTH);
    }

    #[test]
    fn sections_are_told_in_their_order() {
        let open = [true, false, true, false, false];
        let settings = PanelSettings::default().with_open(open);
        assert!(settings.channel && !settings.plan && settings.conditions);
        assert_eq!(settings.open(), open);
    }
}
