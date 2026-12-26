/// The part of the radio spectrum shown across the width of the display.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    pub center_hz: f64,
    pub span_hz: f64,
}

impl View {
    /// Zooming in stops here.
    pub const MIN_SPAN_HZ: f64 = 200.0;

    pub fn new(center_hz: f64, span_hz: f64) -> View {
        View { center_hz, span_hz }
    }

    pub fn f_lo(&self) -> f64 {
        self.center_hz - self.span_hz / 2.0
    }

    pub fn f_hi(&self) -> f64 {
        self.center_hz + self.span_hz / 2.0
    }

    /// Frequency at horizontal position `x`, 0 at the left edge and 1 at the
    /// right.
    pub fn freq_at(&self, x: f64) -> f64 {
        self.f_lo() + x * self.span_hz
    }

    /// Horizontal position of a frequency, 0 at the left edge and 1 at the
    /// right; outside that for frequencies out of view.
    pub fn x_of(&self, freq_hz: f64) -> f64 {
        (freq_hz - self.f_lo()) / self.span_hz
    }

    /// The frequency a pointer at `x` of `width` pixels points at: rounded to
    /// the finest step a pixel can tell apart, so that pointing at a signal
    /// gives a round number.
    pub fn pointed_at(&self, x: f64, width: f64) -> f64 {
        let step = 10f64
            .powf((self.span_hz / width).log10().floor())
            .clamp(1.0, 1000.0);
        (self.freq_at(x / width) / step).round() * step
    }

    /// Changes the span by `factor` (below one zooms in), keeping the
    /// frequency under position `x` where it is.
    pub fn zoom(&mut self, x: f64, factor: f64, max_span_hz: f64) {
        let anchor = self.freq_at(x);
        let span =
            (self.span_hz * factor).clamp(Self::MIN_SPAN_HZ, max_span_hz.max(Self::MIN_SPAN_HZ));
        self.center_hz = anchor + (0.5 - x) * span;
        self.span_hz = span;
    }

    /// Moves the content by `dx` of the display width; positive moves it to
    /// the right, towards lower frequencies in view.
    pub fn pan(&mut self, dx: f64) {
        self.center_hz -= dx * self.span_hz;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edges_and_positions() {
        let view = View::new(7_100_000.0, 200_000.0);
        assert_eq!((view.f_lo(), view.f_hi()), (7_000_000.0, 7_200_000.0));
        assert_eq!(view.freq_at(0.25), 7_050_000.0);
    }

    #[test]
    fn zoom_keeps_the_frequency_under_the_pointer() {
        let mut view = View::new(7_100_000.0, 200_000.0);
        let under_pointer = view.freq_at(0.8);
        view.zoom(0.8, 0.5, 1e6);
        assert_eq!(view.span_hz, 100_000.0);
        assert!((view.freq_at(0.8) - under_pointer).abs() < 1e-6);
        view.zoom(0.8, 4.0, 1e6);
        assert!((view.freq_at(0.8) - under_pointer).abs() < 1e-6);
    }

    #[test]
    fn zoom_is_limited() {
        let mut view = View::new(7_100_000.0, 200_000.0);
        view.zoom(0.5, 1e-9, 1e6);
        assert_eq!(view.span_hz, View::MIN_SPAN_HZ);
        view.zoom(0.5, 1e12, 1e6);
        assert_eq!(view.span_hz, 1e6);
        assert_eq!(view.center_hz, 7_100_000.0);
    }

    #[test]
    fn pan_moves_by_a_fraction_of_the_span() {
        let mut view = View::new(7_100_000.0, 200_000.0);
        view.pan(0.1);
        assert_eq!(view.center_hz, 7_080_000.0);
        view.pan(-0.1);
        assert_eq!(view.center_hz, 7_100_000.0);
    }

    #[test]
    fn pointing_gives_round_frequencies() {
        // 768 kHz across 1000 pixels: a pixel is 768 Hz, so hundreds.
        let wide = View::new(7_100_000.0, 768_000.0);
        assert_eq!(wide.pointed_at(500.0, 1000.0), 7_100_000.0);
        assert_eq!(wide.pointed_at(630.0, 1000.0), 7_199_800.0);
        // 20 kHz across 1000 pixels: tens.
        let near = View::new(7_100_000.0, 20_000.0);
        assert_eq!(near.pointed_at(617.3, 1000.0), 7_102_350.0);
        // Never coarser than a kilohertz, nor finer than a hertz.
        let whole = View::new(100e6, 20e6);
        assert_eq!(whole.pointed_at(1.0, 1000.0) % 1000.0, 0.0);
    }
}
