use hugin_types::StreamTime;
use std::time::Instant;

/// How unevenly audio packets arrive, and so how much must be kept in
/// hand before the sound card: packets that come like clockwork need
/// little, those that come in bunches need more.
///
/// The measure is that of RTP (RFC 3550): how much the time between two
/// arrivals differs from the time between the two packets' own stamps,
/// smoothed.
#[derive(Debug, Default)]
pub struct JitterMeter {
    last: Option<(u64, Instant)>,
    jitter_us: f64,
}

impl JitterMeter {
    /// The least and the most that is kept in hand, in milliseconds.
    /// The least is what has served a local engine well: less leaves
    /// too little for a sound card that asks for 40 ms at a time.
    pub const CUSHION_MS: std::ops::RangeInclusive<u32> = 120..=400;

    /// A difference this large is no jitter but another stream.
    const BREAK_US: f64 = 1e6;

    pub fn new() -> JitterMeter {
        JitterMeter::default()
    }

    /// Takes in a packet stamped `t` that arrived at `arrival`.
    pub fn packet(&mut self, t: StreamTime, arrival: Instant) {
        let t = t.as_micros();
        if let Some((last_t, last_arrival)) = self.last
            && t >= last_t
        {
            let between_arrivals = arrival.saturating_duration_since(last_arrival);
            let late = between_arrivals.as_micros() as f64 - (t - last_t) as f64;
            if late.abs() < Self::BREAK_US {
                self.jitter_us += (late.abs() - self.jitter_us) / 16.0;
            }
        }
        self.last = Some((t, arrival));
    }

    pub fn jitter_ms(&self) -> f64 {
        self.jitter_us / 1e3
    }

    /// What to keep in hand before the sound card, in milliseconds: a
    /// tenth of a second and five times the jitter, within `CUSHION_MS`.
    pub fn cushion_ms(&self) -> u32 {
        let wanted = 100.0 + 5.0 * self.jitter_ms();
        (wanted.round() as u32).clamp(*Self::CUSHION_MS.start(), *Self::CUSHION_MS.end())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const STEP: u64 = 20_000;

    /// Feeds packets that arrive `late_us(n)` after their time.
    fn fed(packets: u64, late_us: impl Fn(u64) -> u64) -> JitterMeter {
        let start = Instant::now();
        let mut meter = JitterMeter::new();
        for n in 0..packets {
            let arrival = start + Duration::from_micros(n * STEP + late_us(n));
            meter.packet(StreamTime(n * STEP), arrival);
        }
        meter
    }

    #[test]
    fn packets_on_time_need_the_smallest_cushion() {
        let meter = fed(200, |_| 0);
        assert!(meter.jitter_ms() < 0.1, "{}", meter.jitter_ms());
        assert_eq!(meter.cushion_ms(), 120);
        // A constant delay is no jitter.
        assert_eq!(fed(200, |_| 150_000).cushion_ms(), 120);
    }

    #[test]
    fn uneven_arrival_asks_for_more() {
        // In pairs, as from a receiver that delivers 40 ms at a time.
        let meter = fed(400, |n| if n % 2 == 0 { 20_000 } else { 0 });
        assert!(
            (meter.jitter_ms() - 20.0).abs() < 2.0,
            "{}",
            meter.jitter_ms()
        );
        let cushion = meter.cushion_ms();
        assert!((180..=220).contains(&cushion), "{cushion}");
    }

    #[test]
    fn the_cushion_has_a_ceiling() {
        let meter = fed(400, |n| if n % 2 == 0 { 300_000 } else { 0 });
        assert_eq!(meter.cushion_ms(), 400);
    }

    #[test]
    fn a_new_stream_is_no_jitter() {
        let start = Instant::now();
        let mut meter = JitterMeter::new();
        for n in 0..100 {
            meter.packet(
                StreamTime(n * STEP),
                start + Duration::from_micros(n * STEP),
            );
        }
        // The stream's clock starts over; arrival goes on.
        for n in 0..100 {
            let arrival = start + Duration::from_micros((100 + n) * STEP);
            meter.packet(StreamTime(n * STEP), arrival);
        }
        assert!(meter.jitter_ms() < 0.5, "{}", meter.jitter_ms());
    }
}
