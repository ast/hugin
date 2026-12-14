use crate::UtcTime;
use serde::{Deserialize, Serialize};

const DAY_NAMES: [&str; 7] = ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"];
const MONTH_NAMES: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// Every day of the week.
const EVERY_DAY: u8 = 0x7f;

/// When a station is on the air, in UTC.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "ScheduleText", into = "ScheduleText")]
pub struct Schedule {
    /// Minutes after midnight it begins and ends; ending at or before the
    /// beginning means the next day. Equal, or 0 and 1440: all day.
    pub start_min: u16,
    pub stop_min: u16,
    /// The days of the week it begins on: bit 0 is Monday.
    pub days: u8,
    /// The one date of the year it is on: month and day.
    pub date: Option<(u8, u8)>,
}

/// A schedule as written in a file: `{ time = "0600-0800", days = "Mo-Fr" }`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ScheduleText {
    /// `HHMM-HHMM`.
    time: String,
    /// `Mo-Fr`, `Tu,Th`, `SaSu`, `135`, or a date as `24Dec`. Left out:
    /// every day.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    days: String,
}

impl Schedule {
    /// A schedule from its two texts, as EiBi and the plan files write
    /// them. `None` if the time makes no sense; days that are not
    /// understood (`irr`, `alt`) are every day.
    pub fn parse(time: &str, days: &str) -> Option<Schedule> {
        let (start, stop) = time.trim().split_once('-')?;
        let minutes = |text: &str| {
            let text = text.trim();
            if text.len() != 4 || !text.bytes().all(|byte| byte.is_ascii_digit()) {
                return None;
            }
            let (hours, minutes): (u16, u16) = (text[..2].parse().ok()?, text[2..].parse().ok()?);
            (hours <= 24 && minutes < 60 && hours * 60 + minutes <= 1440)
                .then_some(hours * 60 + minutes)
        };
        let (days, date) = parse_days(days.trim());
        Some(Schedule {
            start_min: minutes(start)?,
            stop_min: minutes(stop)?,
            days,
            date,
        })
    }

    /// Whether it is on the air at a moment.
    pub fn on_air(&self, now: UtcTime) -> bool {
        let minute = now.minute_of_day();
        let (start, stop) = (self.start_min % 1440, self.stop_min % 1440);
        // The day it began: today, or yesterday if it runs past midnight
        // and it is now the small hours.
        let began = if start == stop {
            Some(now)
        } else if start < stop {
            (start..stop).contains(&minute).then_some(now)
        } else if minute >= start {
            Some(now)
        } else if minute < stop {
            Some(now.plus(-86_400))
        } else {
            None
        };
        let Some(began) = began else { return false };
        if let Some((month, day)) = self.date {
            let (_, now_month, now_day) = began.date();
            return (month, day) == (now_month, now_day);
        }
        self.days & (1 << began.weekday()) != 0
    }
}

/// The days of the week, and the one date if that is what is given.
fn parse_days(text: &str) -> (u8, Option<(u8, u8)>) {
    if text.is_empty() {
        return (EVERY_DAY, None);
    }
    // 135: Monday, Wednesday, Friday.
    if text.bytes().all(|byte| (b'1'..=b'7').contains(&byte)) {
        let days = text.bytes().fold(0, |days, byte| days | 1 << (byte - b'1'));
        return (days, None);
    }
    // 24Dec: that date only.
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 0
        && let Some(month) = MONTH_NAMES.iter().position(|name| *name == &text[digits..])
        && let Ok(day) = text[..digits].parse::<u8>()
    {
        return (EVERY_DAY, Some((month as u8 + 1, day)));
    }
    let day = |name: &str| DAY_NAMES.iter().position(|day| *day == name);
    // Mo-Fr, and We-Mo round the weekend.
    if let Some((from, to)) = text.split_once('-')
        && let (Some(from), Some(to)) = (day(from), day(to))
    {
        let mut days = 0;
        let mut at = from;
        loop {
            days |= 1 << at;
            if at == to {
                break;
            }
            at = (at + 1) % 7;
        }
        return (days, None);
    }
    // Tu,Th and SaSu and 1.Sa: every day that is named.
    let named = DAY_NAMES
        .iter()
        .enumerate()
        .filter(|(_, name)| text.contains(*name))
        .fold(0, |days, (index, _)| days | 1 << index);
    if named != 0 {
        (named, None)
    } else {
        (EVERY_DAY, None)
    }
}

impl TryFrom<ScheduleText> for Schedule {
    type Error = String;

    fn try_from(text: ScheduleText) -> Result<Self, String> {
        Schedule::parse(&text.time, &text.days)
            .ok_or_else(|| format!("\"{}\" is not a time like 0600-0800", text.time))
    }
}

impl From<Schedule> for ScheduleText {
    fn from(schedule: Schedule) -> Self {
        let clock = |minutes: u16| format!("{:02}{:02}", minutes / 60, minutes % 60);
        let days = match schedule.date {
            Some((month, day)) => format!("{day}{}", MONTH_NAMES[(month as usize - 1) % 12]),
            None if schedule.days & EVERY_DAY == EVERY_DAY => String::new(),
            None => DAY_NAMES
                .iter()
                .enumerate()
                .filter(|(index, _)| schedule.days & (1 << index) != 0)
                .map(|(_, name)| *name)
                .collect::<Vec<_>>()
                .join(","),
        };
        ScheduleText {
            time: format!("{}-{}", clock(schedule.start_min), clock(schedule.stop_min)),
            days,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Monday.
    fn monday(hour: u8, minute: u8) -> UtcTime {
        UtcTime::from_date(2026, 12, 14, hour, minute)
    }

    fn schedule(time: &str, days: &str) -> Schedule {
        Schedule::parse(time, days).expect("a schedule")
    }

    #[test]
    fn on_the_air_between_its_times() {
        let morning = schedule("0600-0800", "");
        assert!(!morning.on_air(monday(5, 59)));
        assert!(morning.on_air(monday(6, 0)));
        assert!(morning.on_air(monday(7, 59)));
        assert!(!morning.on_air(monday(8, 0)));
        let always = schedule("0000-2400", "");
        assert!(always.on_air(monday(0, 0)) && always.on_air(monday(23, 59)));
    }

    #[test]
    fn past_midnight_belongs_to_the_day_it_began() {
        // Sunday evening into Monday morning.
        let night = schedule("2200-0200", "Su");
        assert!(night.on_air(monday(1, 30)));
        assert!(!night.on_air(monday(2, 0)));
        // Monday evening is not Sunday's.
        assert!(!night.on_air(monday(23, 0)));
        assert!(night.on_air(monday(23, 0).plus(6 * 86_400)));
    }

    #[test]
    fn days_as_they_are_written() {
        let days = |text: &str| schedule("0000-2400", text).days;
        assert_eq!(days(""), 0x7f);
        assert_eq!(days("Mo-Fr"), 0b001_1111);
        assert_eq!(days("We-Mo"), 0b111_1101);
        assert_eq!(days("Tu,Th"), 0b000_1010);
        assert_eq!(days("SaSu"), 0b110_0000);
        assert_eq!(days("157"), 0b101_0001);
        assert_eq!(days("1.Sa"), 0b010_0000);
        assert_eq!(days("irr"), 0x7f);
        let eve = schedule("0800-0900", "24Dec");
        assert_eq!(eve.date, Some((12, 24)));
        assert!(eve.on_air(UtcTime::from_date(2026, 12, 24, 8, 30)));
        assert!(!eve.on_air(UtcTime::from_date(2026, 12, 25, 8, 30)));
        assert!(Schedule::parse("0600", "").is_none());
        assert!(Schedule::parse("0660-0700", "").is_none());
    }

    #[test]
    fn a_schedule_is_written_as_it_is_read() {
        #[derive(Serialize, Deserialize, PartialEq, Debug)]
        struct Holder {
            schedule: Schedule,
        }
        for (time, days) in [
            ("0600-0800", "Mo,We"),
            ("2200-0200", ""),
            ("0800-0900", "24Dec"),
        ] {
            let holder = Holder {
                schedule: schedule(time, days),
            };
            let text = toml::to_string(&holder).unwrap();
            assert!(text.contains(time), "{text}");
            assert_eq!(toml::from_str::<Holder>(&text).unwrap(), holder);
        }
        assert!(toml::from_str::<Holder>("schedule = { time = \"soon\" }").is_err());
    }
}
