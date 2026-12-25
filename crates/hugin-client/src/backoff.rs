use std::time::Duration;

/// How long to wait before trying an engine again: half a second at
/// first, twice as long each time up to ten seconds, and never quite the
/// same, so that many clients of one engine do not all come back at once.
#[derive(Debug, Clone)]
pub struct Backoff {
    next: Duration,
    rng: fastrand::Rng,
}

impl Backoff {
    pub const FIRST: Duration = Duration::from_millis(500);
    pub const LONGEST: Duration = Duration::from_secs(10);
    /// How far a wait may be from its nominal length, either way.
    pub const SPREAD: f64 = 0.2;

    pub fn new() -> Backoff {
        Backoff::seeded(fastrand::u64(..))
    }

    /// One whose waits are the same every time, for tests.
    pub fn seeded(seed: u64) -> Backoff {
        Backoff {
            next: Self::FIRST,
            rng: fastrand::Rng::with_seed(seed),
        }
    }

    /// The wait before the next attempt.
    pub fn next_delay(&mut self) -> Duration {
        let nominal = self.next;
        self.next = (nominal * 2).min(Self::LONGEST);
        nominal.mul_f64(1.0 + Self::SPREAD * (2.0 * self.rng.f64() - 1.0))
    }

    /// After a connection that held: begin from the short wait again.
    pub fn reset(&mut self) {
        self.next = Self::FIRST;
    }
}

impl Default for Backoff {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(delay: Duration, nominal: f64) -> bool {
        let secs = delay.as_secs_f64();
        secs >= nominal * 0.8 - 1e-9 && secs <= nominal * 1.2 + 1e-9
    }

    #[test]
    fn waits_double_up_to_ten_seconds() {
        let mut backoff = Backoff::seeded(1);
        for nominal in [0.5, 1.0, 2.0, 4.0, 8.0, 10.0, 10.0, 10.0] {
            let delay = backoff.next_delay();
            assert!(near(delay, nominal), "{delay:?} for {nominal}");
        }
    }

    #[test]
    fn a_reset_begins_again() {
        let mut backoff = Backoff::seeded(2);
        for _ in 0..5 {
            backoff.next_delay();
        }
        backoff.reset();
        assert!(near(backoff.next_delay(), 0.5));
    }

    #[test]
    fn waits_are_not_all_alike() {
        let mut backoff = Backoff::seeded(3);
        let waits: Vec<Duration> = (0..8)
            .map(|_| {
                backoff.reset();
                backoff.next_delay()
            })
            .collect();
        assert!(waits.iter().any(|wait| *wait != waits[0]));
    }
}
