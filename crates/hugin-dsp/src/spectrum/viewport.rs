/// Reduces full-resolution spectrum rows to a viewer's window: a frequency
/// range shown in a given number of columns.
///
/// Rows are linear power. They are accumulated until `reset`, so several can
/// be merged into one output row without losing a short burst: the maximum
/// trace holds the peak of every bin and row that fell into a column. Levels
/// are converted to dB only when read, once per column, so reducing a
/// million-point row costs a comparison per bin and no logarithms.
#[derive(Debug, Clone)]
pub struct Viewport {
    f_lo: f64,
    f_hi: f64,
    /// Which statistics are kept: max, avg, min.
    want: (bool, bool, bool),
    /// For each column, the range of row bins it covers, if any.
    ranges: Vec<Option<(usize, usize)>>,
    /// Centre frequency, sample rate and length of the rows `ranges` is for.
    geometry: Option<(f64, f64, usize)>,
    max: Vec<f32>,
    min: Vec<f32>,
    sum: Vec<f64>,
    /// Bins accumulated per column; zero means no data.
    count: Vec<u32>,
    rows: u32,
}

impl Viewport {
    /// A window from `f_lo` to `f_hi` (absolute Hz) in `bins` columns,
    /// keeping all three statistics.
    pub fn new(f_lo: f64, f_hi: f64, bins: usize) -> Viewport {
        Viewport::with_traces(f_lo, f_hi, bins, true, true, true)
    }

    /// Like `new`, but only does the work for the statistics asked for. The
    /// accessors of the others report no data.
    pub fn with_traces(
        f_lo: f64,
        f_hi: f64,
        bins: usize,
        max: bool,
        avg: bool,
        min: bool,
    ) -> Viewport {
        assert!(
            f_hi > f_lo && bins > 0,
            "a viewport needs a positive width and at least one bin"
        );
        Viewport {
            f_lo,
            f_hi,
            want: (max, avg, min),
            ranges: vec![None; bins],
            geometry: None,
            max: vec![0.0; bins],
            min: vec![f32::INFINITY; bins],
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

    /// Accumulates one row of linear power with DC in bin `len / 2`, taken
    /// at `center_hz` and `sample_rate`.
    pub fn add(&mut self, center_hz: f64, sample_rate: f64, power: &[f32]) {
        let geometry = (center_hz, sample_rate, power.len());
        if self.geometry != Some(geometry) {
            self.map_columns(center_hz, sample_rate, power.len());
            self.geometry = Some(geometry);
        }
        let (want_max, want_avg, want_min) = self.want;

        for (column, range) in self.ranges.iter().enumerate() {
            let Some((start, end)) = *range else { continue };
            // A column's bins are few enough to stay in the nearest cache,
            // so a pass per statistic costs only what that statistic does:
            // a viewer that asks for one does not pay for three.
            let bins = &power[start..end];
            if want_max {
                self.max[column] = self.max[column].max(highest(bins));
            }
            if want_min {
                self.min[column] = self.min[column].min(lowest(bins));
            }
            if want_avg {
                self.sum[column] += total(bins);
            }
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

    /// `values` in dBFS per column, NaN where the column has no data or the
    /// statistic was not asked for.
    fn in_db<'a>(
        &'a self,
        wanted: bool,
        values: impl Iterator<Item = f64> + 'a,
    ) -> impl Iterator<Item = f32> + 'a {
        values.zip(&self.count).map(move |(value, &count)| {
            if wanted && count > 0 {
                (10.0 * value.log10()) as f32
            } else {
                f32::NAN
            }
        })
    }

    /// Highest level per column in dBFS.
    pub fn max_db(&self) -> impl Iterator<Item = f32> + '_ {
        self.in_db(self.want.0, self.max.iter().map(|&p| p as f64))
    }

    /// Mean power per column in dBFS.
    pub fn avg_db(&self) -> impl Iterator<Item = f32> + '_ {
        let means = self
            .sum
            .iter()
            .zip(&self.count)
            .map(|(&sum, &count)| sum / count.max(1) as f64);
        self.in_db(self.want.1, means)
    }

    /// Lowest level per column in dBFS.
    pub fn min_db(&self) -> impl Iterator<Item = f32> + '_ {
        self.in_db(self.want.2, self.min.iter().map(|&p| p as f64))
    }

    /// Starts a new accumulation.
    pub fn reset(&mut self) {
        self.max.fill(0.0);
        self.min.fill(f32::INFINITY);
        self.sum.fill(0.0);
        self.count.fill(0);
        self.rows = 0;
    }
}

/// Values taken side by side by the reductions below: as many as fit the
/// widest registers in common use, which the compiler then uses.
///
/// A single running maximum or sum over floats has to be worked out one
/// value after the other, each waiting for the one before; `LANES` of them
/// are independent, and are made into vector code.
const LANES: usize = 8;

/// The higher of two powers. Not `f32::max`, whose care for NaN costs three
/// more operations per value: a NaN, which a power never is, is passed over.
fn higher(a: f32, b: f32) -> f32 {
    if b > a { b } else { a }
}

fn lower(a: f32, b: f32) -> f32 {
    if b < a { b } else { a }
}

/// The highest of `bins`, zero if there are none.
fn highest(bins: &[f32]) -> f32 {
    let mut lanes = [0.0f32; LANES];
    let (chunks, rest) = bins.as_chunks::<LANES>();
    for chunk in chunks {
        for (lane, &p) in lanes.iter_mut().zip(chunk) {
            *lane = higher(*lane, p);
        }
    }
    lanes.iter().chain(rest).fold(0.0, |acc, &p| higher(acc, p))
}

/// The lowest of `bins`, infinity if there are none.
fn lowest(bins: &[f32]) -> f32 {
    let mut lanes = [f32::INFINITY; LANES];
    let (chunks, rest) = bins.as_chunks::<LANES>();
    for chunk in chunks {
        for (lane, &p) in lanes.iter_mut().zip(chunk) {
            *lane = lower(*lane, p);
        }
    }
    lanes
        .iter()
        .chain(rest)
        .fold(f32::INFINITY, |acc, &p| lower(acc, p))
}

/// The sum of `bins`. The lanes are short sums in `f32`, widened only when
/// put together, which loses nothing a single running sum would have kept.
fn total(bins: &[f32]) -> f64 {
    let mut lanes = [0.0f32; LANES];
    let (chunks, rest) = bins.as_chunks::<LANES>();
    for chunk in chunks {
        for (lane, &p) in lanes.iter_mut().zip(chunk) {
            *lane += p;
        }
    }
    lanes.iter().chain(rest).map(|&p| p as f64).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reducing_in_lanes_gives_what_one_at_a_time_does() {
        let mut state = 7u32;
        let mut value = || {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            // Powers over twelve decades, as a row has.
            10f32.powf((state >> 8) as f32 / (1u32 << 24) as f32 * 12.0 - 12.0)
        };
        for len in 0..=70 {
            let bins: Vec<f32> = (0..len).map(|_| value()).collect();
            assert_eq!(
                highest(&bins),
                bins.iter().fold(0.0f32, |acc, &p| acc.max(p)),
                "{len}"
            );
            assert_eq!(
                lowest(&bins),
                bins.iter().fold(f32::INFINITY, |acc, &p| acc.min(p)),
                "{len}"
            );
            let sum = total(&bins);
            let plain: f64 = bins.iter().map(|&p| p as f64).sum();
            assert!(
                (sum - plain).abs() <= plain * 1e-6,
                "{len}: {sum} != {plain}"
            );
        }
    }

    /// An 8-bin row at 8 kHz around 100 kHz: bins centred on 96..=103 kHz.
    const CENTER: f64 = 100_000.0;
    const RATE: f64 = 8_000.0;
    const ROW_DB: [f32; 8] = [-80.0, -70.0, -60.0, -50.0, -40.0, -30.0, -20.0, -10.0];

    fn power(db: &[f32]) -> Vec<f32> {
        db.iter().map(|&db| 10f32.powf(db / 10.0)).collect()
    }

    fn row() -> Vec<f32> {
        power(&ROW_DB)
    }

    fn close(got: impl Iterator<Item = f32>, expected: &[f32]) {
        let got: Vec<f32> = got.collect();
        assert_eq!(got.len(), expected.len());
        for (i, (a, b)) in got.iter().zip(expected).enumerate() {
            assert!(
                (a - b).abs() < 1e-3 || (a.is_nan() && b.is_nan()),
                "column {i}: {a} != {b} (got {got:?})"
            );
        }
    }

    #[test]
    fn whole_band_at_full_resolution() {
        let mut viewport = Viewport::new(95_500.0, 103_500.0, 8);
        viewport.add(CENTER, RATE, &row());
        close(viewport.max_db(), &ROW_DB);
        close(viewport.min_db(), &ROW_DB);
        close(viewport.avg_db(), &ROW_DB);
    }

    #[test]
    fn decimation_keeps_peaks_and_dips() {
        let mut viewport = Viewport::new(95_500.0, 103_500.0, 2);
        viewport.add(CENTER, RATE, &row());
        close(viewport.max_db(), &[-50.0, -10.0]);
        close(viewport.min_db(), &[-80.0, -40.0]);
        // Mean power is dominated by the strongest bin, and lies between
        // the extremes.
        let avg: Vec<f32> = viewport.avg_db().collect();
        assert!((avg[1] - (-10.0 + 10.0 * (1.111f32 / 4.0).log10())).abs() < 0.01);
        assert!(avg[1] > -40.0 && avg[1] < -10.0);
    }

    #[test]
    fn zooming_in_repeats_bins() {
        // 2 kHz around bins 4 and 5, in 8 columns.
        let mut viewport = Viewport::new(99_500.0, 101_500.0, 8);
        viewport.add(CENTER, RATE, &row());
        close(
            viewport.max_db(),
            &[-40.0, -40.0, -40.0, -40.0, -30.0, -30.0, -30.0, -30.0],
        );
    }

    #[test]
    fn outside_the_band_there_is_no_data() {
        let mut viewport = Viewport::new(93_500.0, 97_500.0, 4);
        viewport.add(CENTER, RATE, &row());
        close(viewport.max_db(), &[f32::NAN, f32::NAN, -80.0, -70.0]);
        close(viewport.min_db(), &[f32::NAN, f32::NAN, -80.0, -70.0]);
        assert!(viewport.avg_db().next().unwrap().is_nan());

        let mut far = Viewport::new(200_000.0, 201_000.0, 4);
        far.add(CENTER, RATE, &row());
        assert!(far.max_db().all(|x| x.is_nan()));
    }

    #[test]
    fn rows_accumulate_until_reset() {
        let mut viewport = Viewport::new(95_500.0, 103_500.0, 8);
        viewport.add(CENTER, RATE, &row());
        let mut burst = ROW_DB;
        burst[2] = 0.0;
        burst[5] = -100.0;
        viewport.add(CENTER, RATE, &power(&burst));
        assert_eq!(viewport.rows(), 2);
        let (max, min): (Vec<f32>, Vec<f32>) =
            (viewport.max_db().collect(), viewport.min_db().collect());
        assert!((max[2] - 0.0).abs() < 1e-3 && (min[5] + 100.0).abs() < 1e-3);
        assert!((max[5] + 30.0).abs() < 1e-3);

        viewport.reset();
        assert_eq!(viewport.rows(), 0);
        assert!(viewport.max_db().all(|x| x.is_nan()));
    }

    #[test]
    fn retune_remaps_the_columns() {
        let mut viewport = Viewport::new(95_500.0, 103_500.0, 8);
        viewport.add(CENTER, RATE, &row());
        viewport.reset();
        // Tuned 2 kHz higher, the same row lands two columns to the right.
        viewport.add(CENTER + 2_000.0, RATE, &row());
        close(
            viewport.max_db(),
            &[f32::NAN, f32::NAN, -80.0, -70.0, -60.0, -50.0, -40.0, -30.0],
        );
    }

    #[test]
    fn only_the_wanted_statistics_are_kept() {
        let mut viewport = Viewport::with_traces(95_500.0, 103_500.0, 2, true, false, false);
        viewport.add(CENTER, RATE, &row());
        close(viewport.max_db(), &[-50.0, -10.0]);
        assert!(viewport.min_db().all(|x| x.is_nan()));
        assert!(viewport.avg_db().all(|x| x.is_nan()));
    }

    #[test]
    fn silent_bins_are_minus_infinity_not_an_error() {
        let mut viewport = Viewport::new(95_500.0, 103_500.0, 1);
        let mut silent = row();
        silent[0] = 0.0;
        viewport.add(CENTER, RATE, &silent);
        assert!(viewport.avg_db().next().unwrap().is_finite());
        assert_eq!(viewport.min_db().next().unwrap(), f32::NEG_INFINITY);
    }
}
