/// Removes the constant part of a signal, such as the carrier level left
/// after envelope detection, with a first-order high-pass filter.
#[derive(Debug, Clone)]
pub struct DcBlocker {
    pole: f32,
    last_in: f32,
    last_out: f32,
}

impl DcBlocker {
    /// `corner_hz` is the -3 dB frequency.
    pub fn new(sample_rate: f32, corner_hz: f32) -> Self {
        let pole = 1.0 - std::f32::consts::TAU * corner_hz / sample_rate;
        DcBlocker {
            pole,
            last_in: 0.0,
            last_out: 0.0,
        }
    }

    pub fn process(&mut self, buf: &mut [f32]) {
        for x in buf.iter_mut() {
            let out = *x - self.last_in + self.pole * self.last_out;
            self.last_in = *x;
            self.last_out = out;
            *x = out;
        }
    }

    pub fn reset(&mut self) {
        self.last_in = 0.0;
        self.last_out = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removes_the_offset_and_keeps_the_tone() {
        let rate = 24_000.0;
        let mut buf: Vec<f32> = (0..24_000)
            .map(|i| 0.5 + 0.2 * (std::f32::consts::TAU * 1000.0 * i as f32 / rate).sin())
            .collect();
        DcBlocker::new(rate, 30.0).process(&mut buf);

        let settled = &buf[12_000..];
        let mean = settled.iter().sum::<f32>() / settled.len() as f32;
        let peak = settled.iter().fold(0.0f32, |peak, x| peak.max(x.abs()));
        assert!(mean.abs() < 1e-3, "offset {mean} remains");
        assert!((peak - 0.2).abs() < 0.005, "tone peak {peak}");
    }
}
