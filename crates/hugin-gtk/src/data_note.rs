//! What the status line says of fetching data from elsewhere.

/// Seconds the line says that a fetch went well.
const SHOWN_DONE_S: i64 = 5;
/// Seconds the line says that a fetch failed. Where the data would have
/// been shown says so for as long as it is so.
const SHOWN_FAILED_S: i64 = 30;

/// How a fetch went, for the status line to say for a while.
#[derive(Debug, Clone, PartialEq)]
pub struct DataNote {
    pub text: String,
    /// It did not go as wanted.
    pub problem: bool,
    /// The second, as `UtcTime` counts them, after which it is no news.
    until: i64,
}

impl DataNote {
    /// A fetch went well at the second `now`.
    pub fn done(text: String, now: i64) -> DataNote {
        DataNote {
            text,
            problem: false,
            until: now + SHOWN_DONE_S,
        }
    }

    /// A fetch failed, or could not be begun, at the second `now`.
    pub fn failed(text: String, now: i64) -> DataNote {
        DataNote {
            text,
            problem: true,
            until: now + SHOWN_FAILED_S,
        }
    }

    /// Whether it has been said for long enough at the second `now`.
    pub fn is_over(&self, now: i64) -> bool {
        now > self.until
    }
}

/// What is being fetched, in words; empty when nothing is.
pub fn fetching(schedules: bool, weather: bool) -> String {
    match (schedules, weather) {
        (true, true) => "Fetching broadcast schedules and space weather…",
        (true, false) => "Fetching broadcast schedules…",
        (false, true) => "Fetching space weather…",
        (false, false) => "",
    }
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_is_said_for_longer_than_a_success() {
        let done = DataNote::done("Space weather up to date".into(), 100);
        let failed = DataNote::failed("space weather not fetched".into(), 100);
        assert!(!done.is_over(105));
        assert!(done.is_over(106));
        assert!(!failed.is_over(130));
        assert!(failed.is_over(131));
        assert!(failed.problem && !done.problem);
    }

    #[test]
    fn what_is_fetched_is_named() {
        assert_eq!(fetching(false, false), "");
        assert!(fetching(true, false).contains("schedules"));
        assert!(fetching(false, true).contains("space weather"));
        assert!(fetching(true, true).contains("schedules and space weather"));
    }
}
