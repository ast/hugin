use crate::{Kind, Schedule, UtcTime, ncdxf};
use serde::{Deserialize, Serialize};

/// A frequency with a name: a station, a calling frequency, a bookmark.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Station {
    #[serde(rename = "freq")]
    pub freq_hz: f64,
    pub name: String,
    /// The mode to receive it in, as a demodulator's name ("usb", "cw").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    #[serde(default)]
    pub kind: Kind,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// When it is on the air: `{ time = "0600-0800", days = "Mo-Fr" }`,
    /// in UTC. Without one, always.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule: Option<Schedule>,
}

impl Station {
    /// Whether it is on the air at a moment, as far as its schedule says.
    pub fn on_air(&self, now: UtcTime) -> bool {
        self.schedule
            .as_ref()
            .is_none_or(|schedule| schedule.on_air(now))
    }

    /// The station as it is to be shown at a moment: where several take
    /// turns on the frequency by the clock, the one whose turn it is.
    pub fn at(&self, now: UtcTime) -> Station {
        let mut shown = self.clone();
        if self.kind == Kind::Beacon
            && let Some((call, place)) = ncdxf::on_air(self.freq_hz, now)
        {
            shown.name = format!("{} {call}", self.name);
            shown.note = format!("{place}; a new beacon every ten seconds");
        }
        shown
    }
}
