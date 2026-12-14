use std::time::{SystemTime, UNIX_EPOCH};

/// A moment, in seconds since 1970 UTC, with what schedules ask of it:
/// the time of day, the day of the week and the date, all in UTC.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct UtcTime(pub i64);

const DAY_S: i64 = 86_400;

impl UtcTime {
    pub fn now() -> Self {
        let seconds = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_secs() as i64);
        UtcTime(seconds)
    }

    /// The moment a date and time of day stand for.
    pub fn from_date(year: i32, month: u8, day: u8, hour: u8, minute: u8) -> Self {
        // Days from civil, after Howard Hinnant.
        let year = year as i64 - i64::from(month <= 2);
        let era = year.div_euclid(400);
        let year_of_era = year.rem_euclid(400);
        let month = month as i64;
        let day_of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day as i64 - 1;
        let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
        let days = era * 146_097 + day_of_era - 719_468;
        UtcTime(days * DAY_S + hour as i64 * 3600 + minute as i64 * 60)
    }

    /// So many seconds later, or earlier.
    pub fn plus(self, seconds: i64) -> Self {
        UtcTime(self.0 + seconds)
    }

    /// Whole days since 1970.
    fn days(self) -> i64 {
        self.0.div_euclid(DAY_S)
    }

    /// Minutes since midnight, 0 to 1439.
    pub fn minute_of_day(self) -> u16 {
        (self.0.rem_euclid(DAY_S) / 60) as u16
    }

    /// The day of the week, Monday being 0.
    pub fn weekday(self) -> u8 {
        // 1970 began on a Thursday.
        (self.days() + 3).rem_euclid(7) as u8
    }

    /// Year, month (1 to 12) and day of the month.
    pub fn date(self) -> (i32, u8, u8) {
        let days = self.days() + 719_468;
        let era = days.div_euclid(146_097);
        let day_of_era = days.rem_euclid(146_097);
        let year_of_era =
            (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
        let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
        let shifted_month = (5 * day_of_year + 2) / 153;
        let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
        let month = if shifted_month < 10 {
            shifted_month + 3
        } else {
            shifted_month - 9
        };
        let year = year_of_era + era * 400 + i64::from(month <= 2);
        (year as i32, month as u8, day as u8)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_and_days_of_the_week() {
        assert_eq!(UtcTime(0).date(), (1970, 1, 1));
        assert_eq!(UtcTime(0).weekday(), 3);
        // Monday the 14th of December 2026, 08:12 UTC.
        let then = UtcTime::from_date(2026, 12, 14, 8, 12);
        assert_eq!(then.0, 1_797_235_920);
        assert_eq!(then.date(), (2026, 12, 14));
        assert_eq!(then.weekday(), 0);
        assert_eq!(then.minute_of_day(), 8 * 60 + 12);
        // Leap day, and the day after it.
        let leap = UtcTime::from_date(2028, 2, 29, 23, 59);
        assert_eq!(leap.date(), (2028, 2, 29));
        assert_eq!(leap.plus(60).date(), (2028, 3, 1));
        assert_eq!(leap.plus(60).minute_of_day(), 0);
        // Before 1970 too.
        assert_eq!(UtcTime(-1).date(), (1969, 12, 31));
        assert_eq!(UtcTime(-1).weekday(), 2);
    }
}
