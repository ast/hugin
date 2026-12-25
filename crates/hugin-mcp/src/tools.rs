//! The tools this server offers, one file each. Every tool takes its
//! arguments as a struct, whose JSON schema is what clients are told, and
//! answers with JSON or with a sentence saying what went wrong.

pub mod benchmark;
pub mod channel;
pub mod device;
pub mod engines;
pub mod link;
pub mod measure_audio;
pub mod measure_spectrum;
pub mod ping;
pub mod spectrum_config;
pub mod state;
pub mod stats;
pub mod watch;

/// Seconds a measurement may be asked to take.
pub(crate) const MAX_SECONDS: f64 = 120.0;

/// Checks a duration asked for in a tool call.
pub(crate) fn seconds(value: f64) -> Result<std::time::Duration, String> {
    if value.is_finite() && value > 0.0 && value <= MAX_SECONDS {
        Ok(std::time::Duration::from_secs_f64(value))
    } else {
        Err(format!(
            "seconds must be more than 0 and at most {MAX_SECONDS}, not {value}"
        ))
    }
}
