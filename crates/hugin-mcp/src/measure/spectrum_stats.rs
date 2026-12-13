/// A signal standing out of the noise.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Peak {
    pub freq_hz: f64,
    pub dbfs: f32,
    /// Level over the noise floor, in dB.
    pub snr_db: f32,
}

/// Levels over a band, gathered from the spectrum frames of some time:
/// for each bin the strongest level seen and the mean power.
#[derive(Debug, Clone, PartialEq)]
pub struct SpectrumStats {
    pub f_lo: f64,
    pub f_hi: f64,
    /// Strongest level seen in each bin, in dBFS; `None` where the receiver
    /// has no data.
    max_db: Vec<Option<f32>>,
    /// Sum of the mean power of each bin over the frames, linear.
    mean_power: Vec<f64>,
    frames: usize,
}

/// Bins on either side that belong to a peak: no second peak is reported
/// there.
const PEAK_HALF_WIDTH: usize = 3;

impl SpectrumStats {
    pub fn new(f_lo: f64, f_hi: f64, bins: usize) -> SpectrumStats {
        SpectrumStats {
            f_lo,
            f_hi,
            max_db: vec![None; bins],
            mean_power: vec![0.0; bins],
            frames: 0,
        }
    }

    pub fn bins(&self) -> usize {
        self.max_db.len()
    }

    pub fn frames(&self) -> usize {
        self.frames
    }

    /// Takes in a frame: the strongest and the mean level of each bin in
    /// dBFS, `None` where there is no data.
    pub fn add(&mut self, max: &[Option<f32>], mean: &[Option<f32>]) {
        for (held, &new) in self.max_db.iter_mut().zip(max) {
            *held = match (*held, new) {
                (Some(held), Some(new)) => Some(held.max(new)),
                (held, new) => held.or(new),
            };
        }
        for (sum, &new) in self.mean_power.iter_mut().zip(mean) {
            if let Some(db) = new {
                *sum += 10f64.powf(db as f64 / 10.0);
            }
        }
        self.frames += 1;
    }

    /// Centre frequency of a bin.
    pub fn freq_of(&self, bin: usize) -> f64 {
        self.f_lo + (bin as f64 + 0.5) * (self.f_hi - self.f_lo) / self.bins().max(1) as f64
    }

    fn bin_of(&self, freq_hz: f64) -> Option<usize> {
        let position = (freq_hz - self.f_lo) / (self.f_hi - self.f_lo) * self.bins() as f64;
        (position >= 0.0 && (position as usize) < self.bins()).then_some(position as usize)
    }

    /// Mean level of each bin over the frames, in dBFS.
    fn mean_db(&self) -> Vec<Option<f32>> {
        self.max_db
            .iter()
            .zip(&self.mean_power)
            .map(|(seen, &sum)| {
                seen.filter(|_| sum > 0.0 && self.frames > 0)
                    .map(|_| (10.0 * (sum / self.frames as f64).log10()) as f32)
            })
            .collect()
    }

    /// The noise floor in dBFS per bin: the level half the bins lie under,
    /// in the mean. Signals fill few bins, so they do not move it.
    pub fn noise_floor_db(&self) -> Option<f32> {
        let mut levels: Vec<f32> = self.mean_db().into_iter().flatten().collect();
        if levels.is_empty() {
            return None;
        }
        levels.sort_by(f32::total_cmp);
        Some(levels[levels.len() / 2])
    }

    /// The strongest level seen within a bin of `freq_hz`, in dBFS.
    pub fn level_at(&self, freq_hz: f64) -> Option<f32> {
        let bin = self.bin_of(freq_hz)?;
        let around = bin.saturating_sub(1)..=(bin + 1).min(self.bins() - 1);
        self.max_db[around]
            .iter()
            .flatten()
            .copied()
            .reduce(f32::max)
    }

    /// The `count` strongest signals at least `min_snr_db` over the noise
    /// floor, strongest first.
    pub fn peaks(&self, count: usize, min_snr_db: f32) -> Vec<Peak> {
        let Some(floor) = self.noise_floor_db() else {
            return Vec::new();
        };
        let level = |bin: usize| self.max_db[bin].unwrap_or(f32::MIN);
        let mut tops: Vec<usize> = (0..self.bins())
            .filter(|&bin| {
                let here = level(bin);
                here >= floor + min_snr_db
                    && (bin == 0 || here >= level(bin - 1))
                    && (bin + 1 == self.bins() || here > level(bin + 1))
            })
            .collect();
        tops.sort_by(|&a, &b| level(b).total_cmp(&level(a)));
        let mut chosen: Vec<usize> = Vec::new();
        for bin in tops {
            if chosen.len() == count {
                break;
            }
            if chosen
                .iter()
                .all(|&other| other.abs_diff(bin) > PEAK_HALF_WIDTH)
            {
                chosen.push(bin);
            }
        }
        chosen
            .into_iter()
            .map(|bin| Peak {
                freq_hz: self.freq_of(bin),
                dbfs: level(bin),
                snr_db: level(bin) - floor,
            })
            .collect()
    }

    /// The strongest levels seen, reduced to at most `points` values by
    /// keeping the strongest of each group of bins. Each with the centre
    /// frequency of its group.
    pub fn trace(&self, points: usize) -> Vec<(f64, Option<f32>)> {
        let group = self.bins().div_ceil(points.max(1)).max(1);
        self.max_db
            .chunks(group)
            .enumerate()
            .map(|(index, levels)| {
                let first = index * group;
                let middle = (self.freq_of(first) + self.freq_of(first + levels.len() - 1)) / 2.0;
                (middle, levels.iter().flatten().copied().reduce(f32::max))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A band of 1000 bins of 1 Hz from 1000 Hz, with noise at -100 dBFS.
    fn band() -> SpectrumStats {
        SpectrumStats::new(1000.0, 2000.0, 1000)
    }

    fn frame(signals: &[(usize, f32)]) -> Vec<Option<f32>> {
        let mut levels = vec![Some(-100.0); 1000];
        for &(bin, db) in signals {
            levels[bin] = Some(db);
        }
        levels
    }

    #[test]
    fn peaks_stand_out_of_the_noise() {
        let mut stats = band();
        let levels = frame(&[
            (100, -40.0),
            (101, -43.0),
            (99, -50.0),
            (500, -60.0),
            (700, -95.0),
        ]);
        stats.add(&levels, &levels);
        assert_eq!(stats.frames(), 1);
        assert_eq!(stats.noise_floor_db(), Some(-100.0));

        let peaks = stats.peaks(5, 10.0);
        // The skirts of the strong signal are not signals of their own, and
        // 5 dB over the noise is not enough.
        assert_eq!(peaks.len(), 2);
        assert_eq!(
            peaks[0],
            Peak {
                freq_hz: 1100.5,
                dbfs: -40.0,
                snr_db: 60.0
            }
        );
        assert_eq!(peaks[1].freq_hz, 1500.5);
        assert_eq!(stats.peaks(1, 10.0).len(), 1);
        assert_eq!(stats.peaks(5, 3.0).len(), 3);
    }

    #[test]
    fn the_strongest_seen_is_kept_and_the_mean_is_a_mean() {
        let mut stats = band();
        let quiet = frame(&[]);
        let loud = frame(&[(300, -30.0)]);
        stats.add(&quiet, &quiet);
        stats.add(&loud, &loud);
        stats.add(&quiet, &quiet);
        // A signal there a third of the time is still found at its level.
        assert_eq!(stats.level_at(1300.5), Some(-30.0));
        assert_eq!(stats.level_at(1301.9), Some(-30.0));
        assert_eq!(stats.level_at(1303.5), Some(-100.0));
        assert_eq!(stats.level_at(999.0), None);
        assert_eq!(stats.level_at(2000.0), None);
        assert_eq!(stats.noise_floor_db(), Some(-100.0));
    }

    #[test]
    fn bins_without_data_are_left_out() {
        let mut stats = band();
        let mut levels = frame(&[(900, -20.0)]);
        for level in &mut levels[..600] {
            *level = None;
        }
        stats.add(&levels, &levels);
        assert_eq!(stats.noise_floor_db(), Some(-100.0));
        assert_eq!(stats.level_at(1100.0), None);
        assert_eq!(stats.peaks(3, 10.0).len(), 1);
        let empty = band();
        assert_eq!(empty.noise_floor_db(), None);
        assert!(empty.peaks(3, 10.0).is_empty());
    }

    #[test]
    fn a_reduced_trace_keeps_the_peaks() {
        let mut stats = band();
        let levels = frame(&[(105, -40.0)]);
        stats.add(&levels, &levels);
        let trace = stats.trace(100);
        assert_eq!(trace.len(), 100);
        assert_eq!(trace[10], (1105.0, Some(-40.0)));
        assert_eq!(trace[11].1, Some(-100.0));
        // Asking for more points than there are bins gives the bins.
        assert_eq!(stats.trace(5000).len(), 1000);
    }
}
