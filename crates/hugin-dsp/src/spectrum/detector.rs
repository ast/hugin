/// How signals are told from noise.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DetectorConfig {
    /// Width of the cells the spectrum is judged in, in Hz. Finer than a
    /// bin is as fine as it gets.
    pub cell_hz: f64,
    /// How far over the noise floor a cell must be to count as a signal,
    /// in dB. A signal reaches out to where it falls below half of this.
    pub threshold_db: f32,
    /// Signals closer than this are one: the sidebands and the carrier of
    /// a broadcast, the words of a voice. In Hz.
    pub merge_hz: f64,
    /// The share of the band at each edge that is not looked at, where
    /// the receiver's own filters fall off.
    pub edge: f64,
    /// The noise floor is taken over stretches about this wide, in Hz:
    /// wide enough that no signal fills one, narrow enough to follow a
    /// floor that slopes across the band.
    pub floor_hz: f64,
}

impl Default for DetectorConfig {
    fn default() -> Self {
        DetectorConfig {
            cell_hz: 100.0,
            threshold_db: 8.0,
            merge_hz: 500.0,
            edge: 0.04,
            floor_hz: 50_000.0,
        }
    }
}

/// A stretch of spectrum that stands out of the noise.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Detection {
    /// Where it begins and ends, in Hz.
    pub lo_hz: f64,
    pub hi_hz: f64,
    /// Where it is strongest, in Hz.
    pub peak_hz: f64,
    /// Its strongest cell, in dBFS.
    pub peak_db: f32,
    /// How far that is over the noise floor there, in dB: both as one
    /// bin of the spectrum holds them, so a long FFT makes it large.
    pub snr_db: f32,
}

/// Finds the signals in a spectrum: averages rows of power over time,
/// takes the noise floor from the quieter cells nearby, and reports the
/// stretches that stand out of it.
///
/// It tells that something is there, not what it is.
#[derive(Debug, Clone)]
pub struct Detector {
    config: DetectorConfig,
    /// Power summed over the rows added, per bin.
    sums: Vec<f32>,
    rows: u32,
    /// Centre frequency and sample rate of the rows summed.
    band: (f64, f64),
}

/// Smallest stretch the noise floor is taken over, in cells.
const MIN_FLOOR_CELLS: usize = 16;

/// The share of the cells of a stretch that are taken to be noise at
/// least: the floor is the level this share of them is below.
const QUIET_SHARE: f64 = 0.2;

impl Detector {
    pub fn new(config: DetectorConfig) -> Detector {
        Detector {
            config,
            sums: Vec::new(),
            rows: 0,
            band: (0.0, 0.0),
        }
    }

    /// Rows added since the last report.
    pub fn rows(&self) -> u32 {
        self.rows
    }

    /// Forgets the rows added.
    pub fn reset(&mut self) {
        self.rows = 0;
        self.sums.iter_mut().for_each(|sum| *sum = 0.0);
    }

    /// Takes in a row of linear power, one value per bin with the centre
    /// frequency in bin `len / 2`. A row of another band or length begins
    /// afresh.
    pub fn add(&mut self, power: &[f32], center_hz: f64, sample_rate: f64) {
        if self.sums.len() != power.len() || self.band != (center_hz, sample_rate) {
            self.sums.clear();
            self.sums.resize(power.len(), 0.0);
            self.rows = 0;
            self.band = (center_hz, sample_rate);
        }
        for (sum, &power) in self.sums.iter_mut().zip(power) {
            *sum += power;
        }
        self.rows += 1;
    }

    /// The signals in the rows added, by frequency, and forgets the rows.
    pub fn detect(&mut self) -> Vec<Detection> {
        let detections = self.find();
        self.reset();
        detections
    }

    fn find(&self) -> Vec<Detection> {
        let bins = self.sums.len();
        let (center_hz, sample_rate) = self.band;
        if self.rows == 0 || bins < 2 * MIN_FLOOR_CELLS || sample_rate <= 0.0 {
            return Vec::new();
        }
        let bin_hz = sample_rate / bins as f64;
        let per_cell = ((self.config.cell_hz / bin_hz).round() as usize).max(1);
        let cell_hz = per_cell as f64 * bin_hz;
        let band_lo = center_hz - sample_rate / 2.0;

        // Each cell by its strongest bin, so that a carrier a few hertz
        // wide counts for what it is, in dBFS.
        let scale = 1.0 / self.rows as f32;
        let levels: Vec<f32> = self
            .sums
            .chunks_exact(per_cell)
            .map(|cell| {
                let strongest = cell.iter().copied().fold(0.0f32, f32::max) * scale;
                10.0 * strongest.max(1e-30).log10()
            })
            .collect();
        let cells = levels.len();
        if cells < 2 * MIN_FLOOR_CELLS {
            return Vec::new();
        }
        let floor = self.floor(&levels, cell_hz);

        // A signal is a run of cells over half the threshold with at
        // least one over the whole of it.
        let skip = (cells as f64 * self.config.edge) as usize;
        let threshold = self.config.threshold_db;
        let over = |cell: usize| levels[cell] - floor[cell];
        let mut runs: Vec<(usize, usize)> = Vec::new();
        let mut cell = skip;
        while cell < cells - skip {
            if over(cell) < threshold / 2.0 {
                cell += 1;
                continue;
            }
            let start = cell;
            let mut hot = false;
            while cell < cells - skip && over(cell) >= threshold / 2.0 {
                hot |= over(cell) >= threshold;
                cell += 1;
            }
            if hot {
                runs.push((start, cell));
            }
        }

        // Runs with only a narrow gap between them are one signal.
        let merge_cells = (self.config.merge_hz / cell_hz).round() as usize;
        let mut merged: Vec<(usize, usize)> = Vec::new();
        for (start, end) in runs {
            match merged.last_mut() {
                Some((_, last_end)) if start - *last_end <= merge_cells => *last_end = end,
                _ => merged.push((start, end)),
            }
        }

        merged
            .into_iter()
            .map(|(start, end)| {
                let peak = (start..end)
                    .max_by(|a, b| over(*a).total_cmp(&over(*b)))
                    .unwrap_or(start);
                // Where in its strongest cell it is strongest: to the bin.
                let first = peak * per_cell;
                let strongest = (first..first + per_cell)
                    .max_by(|a, b| self.sums[*a].total_cmp(&self.sums[*b]))
                    .unwrap_or(first);
                Detection {
                    lo_hz: band_lo + start as f64 * cell_hz,
                    hi_hz: band_lo + end as f64 * cell_hz,
                    peak_hz: band_lo + (strongest as f64 + 0.5) * bin_hz,
                    peak_db: levels[peak],
                    snr_db: over(peak),
                }
            })
            .collect()
    }

    /// The noise floor at every cell, in dBFS: the level the quietest
    /// fifth of the cells around it are below, taken stretch by stretch
    /// and drawn as a line between the stretches' middles.
    fn floor(&self, levels: &[f32], cell_hz: f64) -> Vec<f32> {
        let cells = levels.len();
        let stretch =
            ((self.config.floor_hz / cell_hz).round() as usize).clamp(MIN_FLOOR_CELLS, cells);
        let mut scratch: Vec<f32> = Vec::with_capacity(stretch);
        let knots: Vec<(f32, f32)> = levels
            .chunks(stretch)
            .enumerate()
            // A short stretch at the end says too little by itself.
            .filter(|(_, chunk)| chunk.len() >= stretch / 2 || cells < stretch)
            .map(|(index, chunk)| {
                scratch.clear();
                scratch.extend_from_slice(chunk);
                let quiet = ((chunk.len() as f64 * QUIET_SHARE) as usize).min(chunk.len() - 1);
                let (_, level, _) = scratch.select_nth_unstable_by(quiet, f32::total_cmp);
                let middle = index * stretch + chunk.len() / 2;
                (middle as f32, *level)
            })
            .collect();
        (0..cells)
            .map(|cell| {
                let at = cell as f32;
                let next = knots.partition_point(|(middle, _)| *middle <= at);
                match (next.checked_sub(1).map(|i| knots[i]), knots.get(next)) {
                    (Some((x0, y0)), Some(&(x1, y1))) => y0 + (y1 - y0) * (at - x0) / (x1 - x0),
                    (Some((_, level)), None) | (None, Some(&(_, level))) => level,
                    (None, None) => f32::NEG_INFINITY,
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BINS: usize = 65_536;
    const RATE: f64 = 768_000.0;
    const CENTER: f64 = 7_100_000.0;

    /// Rows of noise as an FFT gives it: the power of each bin scattered
    /// about its mean, which is `floor_db` at the lower edge and
    /// `slope_db` more at the upper.
    struct Band {
        random: fastrand::Rng,
        floor_db: f32,
        slope_db: f32,
        /// Carriers: frequency in Hz and level in dBFS.
        carriers: Vec<(f64, f32)>,
        /// Flat signals: from, to in Hz and level in dBFS.
        blocks: Vec<(f64, f64, f32)>,
    }

    impl Band {
        fn quiet(floor_db: f32) -> Band {
            Band {
                random: fastrand::Rng::with_seed(7),
                floor_db,
                slope_db: 0.0,
                carriers: Vec::new(),
                blocks: Vec::new(),
            }
        }

        fn bin_of(freq_hz: f64) -> usize {
            ((freq_hz - (CENTER - RATE / 2.0)) / RATE * BINS as f64) as usize
        }

        fn row(&mut self) -> Vec<f32> {
            let mut row: Vec<f32> = (0..BINS)
                .map(|bin| {
                    let mean_db = self.floor_db + self.slope_db * bin as f32 / BINS as f32;
                    // The power of a noisy bin is exponentially distributed.
                    let scatter = -(1.0 - self.random.f32()).max(1e-9).ln();
                    10f32.powf(mean_db / 10.0) * scatter
                })
                .collect();
            for &(freq_hz, level_db) in &self.carriers {
                row[Self::bin_of(freq_hz)] += 10f32.powf(level_db / 10.0);
            }
            for &(from_hz, to_hz, level_db) in &self.blocks {
                for power in &mut row[Self::bin_of(from_hz)..Self::bin_of(to_hz)] {
                    *power += 10f32.powf(level_db / 10.0);
                }
            }
            row
        }

        /// What a detector finds in a second of it.
        fn detected(&mut self) -> Vec<Detection> {
            let mut detector = Detector::new(DetectorConfig::default());
            for _ in 0..20 {
                detector.add(&self.row(), CENTER, RATE);
            }
            assert_eq!(detector.rows(), 20);
            let found = detector.detect();
            assert_eq!(detector.rows(), 0);
            found
        }
    }

    #[test]
    fn noise_alone_is_no_signal() {
        assert_eq!(Band::quiet(-110.0).detected(), Vec::new());
        // Nor is a floor that slopes across the band.
        let mut sloping = Band::quiet(-120.0);
        sloping.slope_db = 25.0;
        assert_eq!(sloping.detected(), Vec::new());
    }

    #[test]
    fn a_carrier_is_found_where_it_is() {
        let mut band = Band::quiet(-110.0);
        band.carriers.push((7_050_000.0, -80.0));
        let found = band.detected();
        assert_eq!(found.len(), 1, "{found:?}");
        let carrier = found[0];
        assert!(
            (carrier.peak_hz - 7_050_000.0).abs() <= 100.0,
            "{carrier:?}"
        );
        assert!(carrier.lo_hz <= 7_050_000.0 && carrier.hi_hz >= 7_050_000.0);
        assert!(carrier.hi_hz - carrier.lo_hz <= 400.0, "{carrier:?}");
        assert!((carrier.peak_db + 80.0).abs() < 1.5, "{carrier:?}");
        assert!((25.0..35.0).contains(&carrier.snr_db), "{carrier:?}");
    }

    #[test]
    fn a_wide_signal_is_one_signal_of_its_width() {
        let mut band = Band::quiet(-110.0);
        band.blocks.push((7_195_000.0, 7_205_000.0, -90.0));
        // Sidebands with the carrier between them, and gaps of 300 Hz.
        band.blocks.push((7_000_000.0, 7_002_000.0, -85.0));
        band.carriers.push((7_002_150.0, -70.0));
        band.blocks.push((7_002_300.0, 7_004_300.0, -85.0));
        let found = band.detected();
        assert_eq!(found.len(), 2, "{found:?}");
        let (broadcast, wide) = (found[0], found[1]);
        assert!(
            (broadcast.lo_hz - 7_000_000.0).abs() <= 200.0,
            "{broadcast:?}"
        );
        assert!(
            (broadcast.hi_hz - 7_004_300.0).abs() <= 200.0,
            "{broadcast:?}"
        );
        assert!(
            (broadcast.peak_hz - 7_002_150.0).abs() <= 100.0,
            "{broadcast:?}"
        );
        assert!((wide.lo_hz - 7_195_000.0).abs() <= 200.0, "{wide:?}");
        assert!((wide.hi_hz - 7_205_000.0).abs() <= 200.0, "{wide:?}");
    }

    #[test]
    fn signals_are_told_apart_and_weak_ones_left_out() {
        let mut band = Band::quiet(-110.0);
        // Two kilohertz apart: two. Too weak to tell from noise: none.
        band.carriers.push((7_100_000.0, -85.0));
        band.carriers.push((7_102_000.0, -85.0));
        band.carriers.push((7_150_000.0, -108.0));
        let found = band.detected();
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found[0].peak_hz < found[1].peak_hz);
        // A signal on a sloping floor is measured against the floor there.
        let mut sloping = Band::quiet(-120.0);
        sloping.slope_db = 25.0;
        sloping.carriers.push((7_400_000.0, -80.0));
        let found = sloping.detected();
        assert_eq!(found.len(), 1, "{found:?}");
        assert!((10.0..20.0).contains(&found[0].snr_db), "{found:?}");
    }

    #[test]
    fn the_edges_of_the_band_are_not_looked_at() {
        let mut band = Band::quiet(-110.0);
        band.carriers.push((CENTER - RATE / 2.0 + 5_000.0, -60.0));
        assert_eq!(band.detected(), Vec::new());
    }

    #[test]
    fn another_band_begins_afresh() {
        let mut detector = Detector::new(DetectorConfig::default());
        let mut band = Band::quiet(-110.0);
        detector.add(&band.row(), CENTER, RATE);
        detector.add(&band.row(), CENTER, RATE);
        assert_eq!(detector.rows(), 2);
        detector.add(&band.row(), CENTER + 1000.0, RATE);
        assert_eq!(detector.rows(), 1);
        assert!(Detector::new(DetectorConfig::default()).detect().is_empty());
    }
}
