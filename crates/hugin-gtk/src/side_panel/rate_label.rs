/// A sample rate as it is offered for choosing: "768 kS/s", "2.5 MS/s".
pub fn rate_label(hz: f64) -> String {
    if hz >= 1e6 {
        format!("{} MS/s", hz / 1e6)
    } else {
        format!("{} kS/s", hz / 1e3)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rates_read_well() {
        assert_eq!(rate_label(768_000.0), "768 kS/s");
        assert_eq!(rate_label(192_000.0), "192 kS/s");
        assert_eq!(rate_label(2_400_000.0), "2.4 MS/s");
        assert_eq!(rate_label(2_500_000.0), "2.5 MS/s");
        assert_eq!(rate_label(10_000_000.0), "10 MS/s");
        assert_eq!(rate_label(1_000_000.0), "1 MS/s");
    }
}
