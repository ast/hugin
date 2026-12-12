//! Kaiser-window FIR design, in `f64`.

use std::f64::consts::{PI, TAU};

/// Modified Bessel function of the first kind, order zero.
pub fn bessel_i0(x: f64) -> f64 {
    let q = x * x / 4.0;
    let mut term = 1.0;
    let mut sum = 1.0;
    for k in 1..64 {
        term *= q / (k * k) as f64;
        sum += term;
        if term < sum * 1e-17 {
            break;
        }
    }
    sum
}

/// Kaiser window shape parameter for a stopband attenuation in dB.
pub fn kaiser_beta(att_db: f64) -> f64 {
    if att_db > 50.0 {
        0.1102 * (att_db - 8.7)
    } else if att_db >= 21.0 {
        0.5842 * (att_db - 21.0).powf(0.4) + 0.07886 * (att_db - 21.0)
    } else {
        0.0
    }
}

/// Kaiser's estimate of the number of taps for a stopband attenuation in dB
/// and a transition width given as a fraction of the sample rate.
pub fn kaiser_taps(att_db: f64, transition: f64) -> usize {
    ((att_db - 7.95) / (14.36 * transition)).ceil().max(1.0) as usize + 1
}

/// Kaiser-windowed sinc lowpass. `cutoff` is the -6 dB point as a fraction of
/// the sample rate. The passband gain is `2·cutoff·Σwindow`-ish, not one:
/// callers normalise to suit their structure.
pub fn kaiser_lowpass(n_taps: usize, cutoff: f64, beta: f64) -> Vec<f64> {
    let m = (n_taps.max(1) - 1) as f64 / 2.0;
    let i0_beta = bessel_i0(beta);
    (0..n_taps)
        .map(|i| {
            let x = i as f64 - m;
            let sinc = if x.abs() < 1e-9 {
                2.0 * cutoff
            } else {
                (TAU * cutoff * x).sin() / (PI * x)
            };
            let r = if m > 0.0 { x / m } else { 0.0 };
            let window = bessel_i0(beta * (1.0 - r * r).max(0.0).sqrt()) / i0_beta;
            sinc * window
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bessel_i0_known_values() {
        assert!((bessel_i0(0.0) - 1.0).abs() < 1e-15);
        assert!((bessel_i0(1.0) - 1.266_065_877_752_008_4).abs() < 1e-12);
        assert!((bessel_i0(10.0) - 2_815.716_628_466_254).abs() < 1e-8);
    }

    #[test]
    fn lowpass_meets_its_attenuation() {
        let (att, transition, cutoff) = (80.0, 0.05, 0.2);
        let n = kaiser_taps(att, transition);
        let mut h = kaiser_lowpass(n, cutoff, kaiser_beta(att));
        let dc: f64 = h.iter().sum();
        h.iter_mut().for_each(|x| *x /= dc);

        let gain = |f: f64| {
            let (mut re, mut im) = (0.0, 0.0);
            for (i, &c) in h.iter().enumerate() {
                re += c * (TAU * f * i as f64).cos();
                im -= c * (TAU * f * i as f64).sin();
            }
            (re * re + im * im).sqrt()
        };

        for k in 0..=100 {
            let f = (cutoff - transition / 2.0) * k as f64 / 100.0;
            assert!(
                (gain(f) - 1.0).abs() < 1e-3,
                "passband gain at {f} is {}",
                gain(f)
            );
        }
        for k in 0..=200 {
            let f =
                cutoff + transition / 2.0 + (0.5 - cutoff - transition / 2.0) * k as f64 / 200.0;
            let db = 20.0 * gain(f).log10();
            assert!(db < -(att - 2.0), "stopband gain at {f} is {db:.1} dB");
        }
    }
}
