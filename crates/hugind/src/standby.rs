use std::str::FromStr;
use std::time::Duration;

/// `--standby`: how long a receiver may stream for nobody, in seconds, or
/// "never" for a receiver that is never put in standby.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Standby(pub Option<Duration>);

impl FromStr for Standby {
    type Err = String;

    fn from_str(text: &str) -> Result<Standby, String> {
        if text == "never" {
            return Ok(Standby(None));
        }
        match text.parse::<f64>() {
            Ok(seconds) if seconds.is_finite() && seconds >= 0.0 => {
                Ok(Standby(Some(Duration::from_secs_f64(seconds))))
            }
            _ => Err("a number of seconds, or \"never\"".to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seconds_or_never() {
        assert_eq!("30".parse(), Ok(Standby(Some(Duration::from_secs(30)))));
        assert_eq!("0.5".parse(), Ok(Standby(Some(Duration::from_millis(500)))));
        assert_eq!("never".parse(), Ok(Standby(None)));
        assert!("-1".parse::<Standby>().is_err());
        assert!("soon".parse::<Standby>().is_err());
    }
}
