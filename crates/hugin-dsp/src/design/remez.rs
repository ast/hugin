//! Equiripple (Chebyshev-optimal) half-band design by the Remez exchange
//! algorithm, in `f64`.
//!
//! A window design spends its taps unevenly: the ripple is largest next to
//! the transition band and smaller than asked for elsewhere. The optimal
//! filter has the same ripple everywhere, and for a given attenuation and
//! transition width it is the shortest there is. For half-band filters the
//! gain over a Kaiser window is modest, up to a tenth of the taps, but it
//! is had in the decimation stages that run at the receiver's full sample
//! rate, and the result meets its attenuation exactly instead of roughly.
//!
//! The general Parks–McClellan problem is not solved here, only the
//! half-band case, which is simpler and better conditioned. The zero-phase
//! response of a half-band filter is
//!
//! ```text
//! H(ω) = 1/2 + Σ c_j·cos((2j+1)·ω),   j = 0..=k
//! ```
//!
//! and since `H(π-ω) = 1 - H(ω)` the stopband mirrors the passband. So it
//! is enough to make `Σ c_j·cos((2j+1)·ω)` the best approximation of 1/2
//! over the passband `0..=ω_p`: one band, `k+1` coefficients, `k+2` points
//! of alternating error.

use std::f64::consts::{PI, TAU};

/// Exchange steps before giving up. Half-band designs settle in under ten.
const MAX_ITERATIONS: usize = 40;

/// Grid points per coefficient on which the error is searched for extrema.
const GRID_DENSITY: usize = 24;

/// The cosine coefficients of an equiripple half-band design and the ripple
/// they give.
#[derive(Debug, Clone, PartialEq)]
struct Equiripple {
    /// `c_j`, the coefficient of `cos((2j+1)·ω)`.
    coefficients: Vec<f64>,
    /// Largest deviation from the ideal response, the same in passband and
    /// stopband, as an amplitude.
    ripple: f64,
}

impl Equiripple {
    fn attenuation_db(&self) -> f64 {
        -20.0 * self.ripple.max(1e-300).log10()
    }
}

/// `Σ c_j·cos((2j+1)·ω) - 1/2`: the error in the passband.
fn error(coefficients: &[f64], omega: f64) -> f64 {
    coefficients
        .iter()
        .enumerate()
        .map(|(j, c)| c * ((2 * j + 1) as f64 * omega).cos())
        .sum::<f64>()
        - 0.5
}

/// Solves `a·x = b` by Gaussian elimination with partial pivoting. `None`
/// if the system is singular to working precision.
fn solve(mut a: Vec<Vec<f64>>, mut b: Vec<f64>) -> Option<Vec<f64>> {
    let n = b.len();
    for column in 0..n {
        let pivot =
            (column..n).max_by(|&p, &q| a[p][column].abs().total_cmp(&a[q][column].abs()))?;
        if a[pivot][column].abs() < 1e-300 {
            return None;
        }
        a.swap(column, pivot);
        b.swap(column, pivot);
        let (above, below) = a.split_at_mut(column + 1);
        let pivot_row = &above[column];
        for (offset, row) in below.iter_mut().enumerate() {
            let factor = row[column] / pivot_row[column];
            if factor == 0.0 {
                continue;
            }
            for (entry, pivot_entry) in row.iter_mut().zip(pivot_row).skip(column) {
                *entry -= factor * pivot_entry;
            }
            b[column + 1 + offset] -= factor * b[column];
        }
    }
    let mut x = vec![0.0; n];
    for row in (0..n).rev() {
        let known: f64 = (row + 1..n).map(|k| a[row][k] * x[k]).sum();
        x[row] = (b[row] - known) / a[row][row];
    }
    x.iter().all(|value| value.is_finite()).then_some(x)
}

/// The coefficients that give an error of alternating sign and equal size
/// at `points`, one more point than there are coefficients, and that size
/// with the sign it has at the first point.
fn interpolate(points: &[f64]) -> Option<(Vec<f64>, f64)> {
    let n = points.len();
    let rows = points
        .iter()
        .enumerate()
        .map(|(i, &omega)| {
            let mut row: Vec<f64> = (0..n - 1)
                .map(|j| ((2 * j + 1) as f64 * omega).cos())
                .collect();
            // Error = sum - 1/2 = ±δ, so sum ∓ δ = 1/2.
            row.push(if i % 2 == 0 { -1.0 } else { 1.0 });
            row
        })
        .collect();
    let mut solution = solve(rows, vec![0.5; n])?;
    let delta = solution.pop()?;
    Some((solution, delta))
}

/// Picks `count` points of alternating error: the new reference of an
/// exchange step. The grid is cut where the error changes sign and the
/// largest error of each piece is taken, which finds every lobe however
/// narrow it is and however small beside its neighbours.
fn exchange(errors: &[f64], count: usize) -> Option<Vec<usize>> {
    let mut alternating: Vec<usize> = Vec::with_capacity(count + 2);
    for (index, &error) in errors.iter().enumerate() {
        match alternating.last_mut() {
            Some(previous) if (errors[*previous] > 0.0) == (error > 0.0) => {
                if error.abs() > errors[*previous].abs() {
                    *previous = index;
                }
            }
            _ => alternating.push(index),
        }
    }
    // Too many: the smaller of the two at the ends goes, which keeps the
    // signs alternating.
    while alternating.len() > count {
        let first = errors[alternating[0]].abs();
        let end = errors[alternating[alternating.len() - 1]].abs();
        if first < end {
            alternating.remove(0);
        } else {
            alternating.pop();
        }
    }
    (alternating.len() == count).then_some(alternating)
}

/// The best half-band filter with `count` cosine coefficients for a
/// passband reaching `passband_edge` radians per sample, which is below
/// π/2. `None` if the exchange does not settle.
fn design(count: usize, passband_edge: f64) -> Option<Equiripple> {
    let points = count + 1;
    let grid: Vec<f64> = {
        let steps = (points * GRID_DENSITY).max(256);
        (0..=steps)
            .map(|i| passband_edge * i as f64 / steps as f64)
            .collect()
    };
    // Start from points bunched towards the band edge, where the extrema
    // of the result crowd together.
    let mut reference: Vec<usize> = (0..points)
        .map(|i| {
            let position = (PI / 2.0 * i as f64 / (points - 1) as f64).sin();
            (position * (grid.len() - 1) as f64).round() as usize
        })
        .collect();
    reference.dedup();
    if reference.len() != points {
        return None;
    }

    for _ in 0..MAX_ITERATIONS {
        let at: Vec<f64> = reference.iter().map(|&index| grid[index]).collect();
        let (coefficients, delta) = interpolate(&at)?;
        let errors: Vec<f64> = grid
            .iter()
            .map(|&omega| error(&coefficients, omega))
            .collect();
        let worst = errors.iter().fold(0.0f64, |worst, e| worst.max(e.abs()));
        // The error at the reference is the least any filter can have as
        // its largest; once nothing on the grid exceeds it, this filter is
        // the best.
        if worst <= delta.abs() * (1.0 + 1e-6) + 1e-15 {
            return Some(Equiripple {
                coefficients,
                ripple: worst,
            });
        }
        let next = exchange(&errors, points)?;
        if next == reference {
            return Some(Equiripple {
                coefficients,
                ripple: worst,
            });
        }
        reference = next;
    }
    None
}

/// The shortest equiripple half-band filter with a stopband attenuation of
/// at least `att_db`, as a complete impulse response of `4k + 3` taps with
/// a centre tap of one half.
///
/// `transition` is the width of the transition band as a fraction of the
/// sample rate, centred on a quarter of it. The passband ripple equals the
/// stopband ripple, so the gain at 0 Hz is within that of one.
///
/// `None` if no filter of at most `max_len` taps reaches the attenuation,
/// or if the design fails numerically; the caller then falls back on a
/// window design.
pub fn equiripple_halfband(transition: f64, att_db: f64, max_len: usize) -> Option<Vec<f64>> {
    if !(transition > 0.0 && transition < 0.5) {
        return None;
    }
    let passband_edge = TAU * (0.25 - transition / 2.0);
    for count in 1.. {
        let len = 4 * count - 1;
        if len > max_len {
            return None;
        }
        let Some(found) = design(count, passband_edge) else {
            continue;
        };
        if found.attenuation_db() < att_db {
            continue;
        }
        let center = (len - 1) / 2;
        let mut taps = vec![0.0; len];
        for (j, &c) in found.coefficients.iter().enumerate() {
            // H(ω) = h[centre] + 2·Σ h[centre ± m]·cos(m·ω).
            taps[center - (2 * j + 1)] = c / 2.0;
            taps[center + (2 * j + 1)] = c / 2.0;
        }
        taps[center] = 0.5;
        return Some(taps);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::design::kaiser::kaiser_taps;

    /// Zero-phase response of a symmetric filter at `f`, a fraction of the
    /// sample rate.
    fn response(taps: &[f64], f: f64) -> f64 {
        let center = (taps.len() - 1) as f64 / 2.0;
        taps.iter()
            .enumerate()
            .map(|(i, &h)| h * (TAU * f * (i as f64 - center)).cos())
            .sum()
    }

    /// Largest deviation from one in the passband and from zero in the
    /// stopband, in dB.
    fn ripples_db(taps: &[f64], transition: f64) -> (f64, f64) {
        let edge = 0.25 - transition / 2.0;
        let (mut pass, mut stop) = (0.0f64, 0.0f64);
        for i in 0..=4000 {
            let f = edge * i as f64 / 4000.0;
            pass = pass.max((response(taps, f) - 1.0).abs());
            stop = stop.max(response(taps, 0.5 - f).abs());
        }
        (20.0 * pass.log10(), 20.0 * stop.log10())
    }

    #[test]
    fn linear_systems_are_solved() {
        let a = vec![
            vec![0.0, 2.0, 1.0],
            vec![1.0, 1.0, 1.0],
            vec![2.0, 0.0, -1.0],
        ];
        let x = solve(a, vec![7.0, 6.0, -1.0]).unwrap();
        for (got, want) in x.iter().zip([1.0, 2.0, 3.0]) {
            assert!((got - want).abs() < 1e-12);
        }
        assert_eq!(
            solve(vec![vec![1.0, 2.0], vec![2.0, 4.0]], vec![1.0, 2.0]),
            None
        );
    }

    #[test]
    fn designs_have_the_half_band_structure_and_meet_their_attenuation() {
        for (transition, att) in [
            (0.45, 80.0),
            (0.25, 80.0),
            (0.1, 80.0),
            (0.1, 60.0),
            (0.04, 100.0),
        ] {
            let taps = equiripple_halfband(transition, att, 1000).unwrap();
            let len = taps.len();
            assert_eq!(len % 4, 3);
            let center = (len - 1) / 2;
            assert_eq!(taps[center], 0.5);
            for i in 0..center {
                assert_eq!(taps[i], taps[len - 1 - i]);
                if i % 2 == 1 {
                    assert_eq!(taps[i], 0.0);
                }
            }
            let (pass, stop) = ripples_db(&taps, transition);
            assert!(
                pass <= -att + 0.01 && stop <= -att + 0.01,
                "transition {transition}: ripple {pass:.2} dB, stopband {stop:.2} dB, wanted {att}"
            );
        }
    }

    #[test]
    fn the_ripple_is_equal_everywhere() {
        // What makes the design optimal: every stopband lobe is as high as
        // the highest.
        let transition = 0.1;
        let taps = equiripple_halfband(transition, 80.0, 1000).unwrap();
        let start = 0.25 + transition / 2.0;
        let samples: Vec<f64> = (0..=8000)
            .map(|i| response(&taps, start + (0.5 - start) * i as f64 / 8000.0).abs())
            .collect();
        let peaks: Vec<f64> = (1..samples.len() - 1)
            .filter(|&i| samples[i] > samples[i - 1] && samples[i] >= samples[i + 1])
            .map(|i| samples[i])
            .collect();
        assert!(peaks.len() >= 4, "{} lobes", peaks.len());
        let highest = peaks.iter().cloned().fold(0.0, f64::max);
        let lowest = peaks.iter().cloned().fold(f64::MAX, f64::min);
        assert!(
            lowest > highest * 0.98,
            "lobes from {lowest:e} to {highest:e}"
        );
    }

    #[test]
    fn shorter_than_a_window_design() {
        for transition in [0.45, 0.3, 0.2, 0.1, 0.05] {
            let optimal = equiripple_halfband(transition, 80.0, 1000).unwrap().len();
            let mut window = kaiser_taps(80.0, transition).max(3);
            while window % 4 != 3 {
                window += 1;
            }
            assert!(
                optimal <= window,
                "transition {transition}: {optimal} taps against {window}"
            );
        }
        // A Kaiser half-band is already close to optimal, since a window
        // design has equal passband and stopband ripple by nature: the
        // gain is a tap in ten, not a large one.
        let optimal = equiripple_halfband(0.05, 80.0, 1000).unwrap().len();
        assert_eq!(optimal, 95);
        assert_eq!(kaiser_taps(80.0, 0.05), 102);
    }

    #[test]
    fn impossible_demands_are_refused() {
        assert_eq!(equiripple_halfband(0.01, 120.0, 31), None);
        assert_eq!(equiripple_halfband(0.0, 80.0, 1000), None);
        assert_eq!(equiripple_halfband(0.5, 80.0, 1000), None);
    }
}
