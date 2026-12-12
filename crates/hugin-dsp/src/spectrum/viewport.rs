/// Reduces full-resolution spectrum rows to a viewer's window: a frequency
/// range shown in a given number of columns.
///
/// Rows are accumulated until `reset`, so several of them can be merged into
/// one output row without losing a short burst: the maximum trace holds the
/// peak of every bin and row that fell into a column.
#[derive(Debug, Clone)]
pub struct Viewport {
    f_lo: f64,
    f_hi: f64,
    /// For each column, the range of row bins it covers, if any.
    ranges: Vec<Option<(usize, usize)>>,
    /// Centre frequency, sample rate and length of the rows `ranges` is for.
    geometry: Option<(f64, f64, usize)>,
    max: Vec<f32>,
    min: Vec<f32>,
    /// Sum of linear power and number of values in it.
    sum: Vec<f64>,
    count: Vec<u32>,
    rows: u32,
}

impl Viewport {
    /// A window from `f_lo` to `f_hi` (absolute Hz) in `bins` columns.
    pub fn new(f_lo: f64, f_hi: f64, bins: usize) -> Viewport {
        assert!(
            f_hi > f_lo && bins > 0,
            "a viewport needs a positive width and at least one bin"
        );
        Viewport {
            f_lo,
            f_hi,
            ranges: vec![None; bins],
            geometry: None,
            max: vec![f32::NAN; bins],
            min: vec![f32::NAN; bins],
            sum: vec![0.0; bins],
            count: vec![0; bins],
            rows: 0,
        }
    }

    pub fn f_lo(&self) -> f64 {
        self.f_lo
    }

    pub fn f_hi(&self) -> f64 {
        self.f_hi
    }

    pub fn bins(&self) -> usize {
        self.max.len()
    }

    /// Rows accumulated since the last `reset`.
    pub fn rows(&self) -> u32 {
        self.rows
    }

    /// Accumulates one row of dBFS values with DC in bin `len / 2`, taken at
    /// `center_hz` and `sample_rate`.
    pub fn add(&mut self, center_hz: f64, sample_rate: f64, row_db: &[f32]) {
        let geometry = (center_hz, sample_rate, row_db.len());
        if self.geometry != Some(geometry) {
            self.map_columns(center_hz, sample_rate, row_db.len());
            self.geometry = Some(geometry);
        }

        for (column, range) in self.ranges.iter().enumerate() {
            let Some((start, end)) = *range else { continue };
            let (mut max, mut min) = (self.max[column], self.min[column]);
            let mut sum = 0.0;
            for &db in &row_db[start..end] {
                // f32::max and min ignore a NaN operand, which is what an
                // empty column starts as.
                max = max.max(db);
                min = min.min(db);
                sum += 10f64.powf(db as f64 / 10.0);
            }
            self.max[column] = max;
            self.min[column] = min;
            self.sum[column] += sum;
            self.count[column] += (end - start) as u32;
        }
        self.rows += 1;
    }

    fn map_columns(&mut self, center_hz: f64, sample_rate: f64, len: usize) {
        let bin_width = sample_rate / len as f64;
        // Bin `i` is centred on `center + (i - len/2) * bin_width`.
        let band_lo = center_hz - (len / 2) as f64 * bin_width - bin_width / 2.0;
        let column_width = (self.f_hi - self.f_lo) / self.ranges.len() as f64;

        for (column, range) in self.ranges.iter_mut().enumerate() {
            let lo = (self.f_lo + column as f64 * column_width - band_lo) / bin_width;
            let hi = (self.f_lo + (column + 1) as f64 * column_width - band_lo) / bin_width;
            let start = lo.floor().max(0.0) as usize;
            let end = (hi.ceil().max(0.0) as usize).min(len);
            *range = (hi > 0.0 && start < end).then_some((start, end));
        }
    }

    /// Highest level per column in dBFS; NaN where there is no data.
    pub fn max(&self) -> &[f32] {
        &self.max
    }

    /// Lowest level per column in dBFS; NaN where there is no data.
    pub fn min(&self) -> &[f32] {
        &self.min
    }

    /// Mean power per column in dBFS; NaN where there is no data.
    pub fn avg(&self) -> impl Iterator<Item = f32> + '_ {
        self.sum.iter().zip(&self.count).map(|(&sum, &count)| {
            if count == 0 {
                f32::NAN
            } else {
                (10.0 * (sum / count as f64).log10()) as f32
            }
        })
    }

    /// Starts a new accumulation.
    pub fn reset(&mut self) {
        self.max.fill(f32::NAN);
        self.min.fill(f32::NAN);
        self.sum.fill(0.0);
        self.count.fill(0);
        self.rows = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An 8-bin row at 8 kHz around 100 kHz: bins centred on 96..=103 kHz.
    const CENTER: f64 = 100_000.0;
    const RATE: f64 = 8_000.0;

    fn row() -> Vec<f32> {
        vec![-80.0, -70.0, -60.0, -50.0, -40.0, -30.0, -20.0, -10.0]
    }

    #[test]
    fn whole_band_at_full_resolution() {
        let mut viewport = Viewport::new(95_500.0, 103_500.0, 8);
        viewport.add(CENTER, RATE, &row());
        assert_eq!(viewport.max(), row().as_slice());
        assert_eq!(viewport.min(), row().as_slice());
        let avg: Vec<f32> = viewport.avg().collect();
        for (a, b) in avg.iter().zip(row()) {
            assert!((a - b).abs() < 1e-4);
        }
    }

    #[test]
    fn decimation_keeps_peaks() {
        let mut viewport = Viewport::new(95_500.0, 103_500.0, 2);
        viewport.add(CENTER, RATE, &row());
        assert_eq!(viewport.max(), &[-50.0, -10.0]);
        assert_eq!(viewport.min(), &[-80.0, -40.0]);
        // Mean power is dominated by the strongest bin.
        let avg: Vec<f32> = viewport.avg().collect();
        assert!((avg[1] - (-10.0 + 10.0 * (1.111f32 / 4.0).log10())).abs() < 0.01);
    }

    #[test]
    fn zooming_in_repeats_bins() {
        // 2 kHz around bins 4 and 5, in 8 columns.
        let mut viewport = Viewport::new(99_500.0, 101_500.0, 8);
        viewport.add(CENTER, RATE, &row());
        assert_eq!(
            viewport.max(),
            &[-40.0, -40.0, -40.0, -40.0, -30.0, -30.0, -30.0, -30.0]
        );
    }

    #[test]
    fn outside_the_band_there_is_no_data() {
        let mut viewport = Viewport::new(93_500.0, 97_500.0, 4);
        viewport.add(CENTER, RATE, &row());
        let max = viewport.max();
        assert!(max[0].is_nan() && max[1].is_nan());
        assert_eq!(&max[2..], &[-80.0, -70.0]);
        assert!(viewport.avg().next().unwrap().is_nan());

        let mut far = Viewport::new(200_000.0, 201_000.0, 4);
        far.add(CENTER, RATE, &row());
        assert!(far.max().iter().all(|x| x.is_nan()));
    }

    #[test]
    fn rows_accumulate_until_reset() {
        let mut viewport = Viewport::new(95_500.0, 103_500.0, 8);
        viewport.add(CENTER, RATE, &row());
        let mut burst = row();
        burst[2] = 0.0;
        burst[5] = -100.0;
        viewport.add(CENTER, RATE, &burst);
        assert_eq!(viewport.rows(), 2);
        assert_eq!(viewport.max()[2], 0.0);
        assert_eq!(viewport.min()[5], -100.0);
        assert_eq!(viewport.max()[5], -30.0);

        viewport.reset();
        assert_eq!(viewport.rows(), 0);
        assert!(viewport.max().iter().all(|x| x.is_nan()));
    }

    #[test]
    fn retune_remaps_the_columns() {
        let mut viewport = Viewport::new(95_500.0, 103_500.0, 8);
        viewport.add(CENTER, RATE, &row());
        viewport.reset();
        // Tuned 2 kHz higher, the same row lands two columns to the right.
        viewport.add(CENTER + 2_000.0, RATE, &row());
        let max = viewport.max();
        assert!(max[0].is_nan() && max[1].is_nan());
        assert_eq!(&max[2..], &row()[..6]);
    }

    #[test]
    fn silent_bins_do_not_poison_the_average() {
        let mut viewport = Viewport::new(95_500.0, 103_500.0, 1);
        let mut silent = row();
        silent[0] = f32::NEG_INFINITY;
        viewport.add(CENTER, RATE, &silent);
        assert!(viewport.avg().next().unwrap().is_finite());
        assert_eq!(viewport.min()[0], f32::NEG_INFINITY);
    }
}
