/// The spread of a set of numbers, such as round-trip times.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Summary {
    pub count: usize,
    pub min: f64,
    pub mean: f64,
    pub median: f64,
    /// What 95 in 100 stay under.
    pub p95: f64,
    pub max: f64,
    /// Standard deviation.
    pub spread: f64,
}

impl Summary {
    /// `None` if there are no values.
    pub fn of(values: &[f64]) -> Option<Summary> {
        if values.is_empty() {
            return None;
        }
        let mut sorted = values.to_vec();
        sorted.sort_by(f64::total_cmp);
        let count = sorted.len();
        let mean = sorted.iter().sum::<f64>() / count as f64;
        let variance = sorted.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / count as f64;
        // The value at a share of the way through the sorted values.
        let at = |share: f64| sorted[((count - 1) as f64 * share).round() as usize];
        Some(Summary {
            count,
            min: sorted[0],
            mean,
            median: at(0.5),
            p95: at(0.95),
            max: sorted[count - 1],
            spread: variance.sqrt(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_summed_up() {
        let values: Vec<f64> = (1..=100).map(f64::from).rev().collect();
        let summary = Summary::of(&values).unwrap();
        assert_eq!(summary.count, 100);
        assert_eq!((summary.min, summary.max), (1.0, 100.0));
        assert_eq!(summary.mean, 50.5);
        assert_eq!(summary.median, 51.0);
        assert_eq!(summary.p95, 95.0);
        assert!((summary.spread - 28.866).abs() < 0.001);
        assert_eq!(Summary::of(&[]), None);
        assert_eq!(Summary::of(&[7.0]).unwrap().p95, 7.0);
    }
}
