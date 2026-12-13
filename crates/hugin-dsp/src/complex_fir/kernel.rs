use num_complex::Complex32;

/// Sums kept side by side in the dot products, so that the compiler can do
/// them with vector instructions and the processor does not have to wait
/// for one addition before it starts the next.
const LANES: usize = 16;

/// The coefficients of a dot product, laid out for the samples as they lie
/// in memory: real and imaginary parts in turn.
#[derive(Debug, Clone, PartialEq)]
enum Coeffs {
    /// Every tap is real: each tap twice, once for each part of its sample.
    Real(Vec<f32>),
    /// What gives the real part of the product, `(re, -im)` of each tap,
    /// and what gives the imaginary part, `(im, re)`.
    Complex { re: Vec<f32>, im: Vec<f32> },
}

/// A complex impulse response, ready to be applied to a window of samples.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Kernel {
    taps: usize,
    coeffs: Coeffs,
    /// Whether this processor has AVX2.
    #[cfg(target_arch = "x86_64")]
    avx2: bool,
}

/// `coeffs · samples`, as `LANES` partial sums: element `i` goes to sum
/// `i % LANES`, so even sums hold what came of real parts and odd sums
/// what came of imaginary parts.
// Measured: with `as_chunks`, which clippy would have here, the loop is not
// turned into vector instructions as well and takes half as long again.
#[expect(clippy::chunks_exact_to_as_chunks)]
#[inline(always)]
fn partial_sums(coeffs: &[f32], samples: &[f32]) -> [f32; LANES] {
    let mut sums = [0.0f32; LANES];
    let (coeff_chunks, sample_chunks) = (coeffs.chunks_exact(LANES), samples.chunks_exact(LANES));
    let rest = coeff_chunks
        .remainder()
        .iter()
        .zip(sample_chunks.remainder());
    for (c, s) in coeff_chunks.zip(sample_chunks) {
        for lane in 0..LANES {
            sums[lane] += c[lane] * s[lane];
        }
    }
    for (lane, (c, s)) in rest.enumerate() {
        sums[lane] += c * s;
    }
    sums
}

/// The same, compiled for processors with AVX2, where it runs about twice
/// as fast. Only called where `Kernel::new` found them.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
fn partial_sums_avx2(coeffs: &[f32], samples: &[f32]) -> [f32; LANES] {
    partial_sums(coeffs, samples)
}

/// Adds up the sums of even or odd index.
fn every_other(sums: &[f32; LANES], first: usize) -> f32 {
    sums.iter().skip(first).step_by(2).sum()
}

impl Kernel {
    /// `reversed` is the impulse response with its last tap first, to line
    /// up with a window of samples that has the oldest first.
    pub(super) fn new(reversed: &[Complex32]) -> Kernel {
        let coeffs = if reversed.iter().all(|tap| tap.im == 0.0) {
            Coeffs::Real(reversed.iter().flat_map(|tap| [tap.re, tap.re]).collect())
        } else {
            Coeffs::Complex {
                re: reversed.iter().flat_map(|tap| [tap.re, -tap.im]).collect(),
                im: reversed.iter().flat_map(|tap| [tap.im, tap.re]).collect(),
            }
        };
        Kernel {
            taps: reversed.len(),
            coeffs,
            #[cfg(target_arch = "x86_64")]
            avx2: std::arch::is_x86_feature_detected!("avx2"),
        }
    }

    /// Number of taps.
    pub(super) fn len(&self) -> usize {
        self.taps
    }

    /// The filter's output for a window of `len()` samples, oldest first.
    #[inline]
    pub(super) fn dot(&self, window: &[Complex32]) -> Complex32 {
        debug_assert_eq!(window.len(), self.taps);
        // SAFETY: `Complex32` is `repr(C)` with two `f32` fields, so a
        // slice of them is a slice of twice as many `f32`.
        let samples =
            unsafe { std::slice::from_raw_parts(window.as_ptr() as *const f32, window.len() * 2) };
        let sums = |coeffs: &[f32]| {
            #[cfg(target_arch = "x86_64")]
            if self.avx2 {
                // SAFETY: the processor was found to have AVX2.
                return unsafe { partial_sums_avx2(coeffs, samples) };
            }
            partial_sums(coeffs, samples)
        };
        match &self.coeffs {
            Coeffs::Real(doubled) => {
                let sums = sums(doubled);
                Complex32::new(every_other(&sums, 0), every_other(&sums, 1))
            }
            Coeffs::Complex { re, im } => {
                Complex32::new(sums(re).iter().sum(), sums(im).iter().sum())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::design::kaiser::kaiser_bandpass;
    use std::time::Instant;

    /// The sum as it is written down.
    fn plain(reversed: &[Complex32], window: &[Complex32]) -> Complex32 {
        let mut sum = Complex32::default();
        for (&h, &x) in reversed.iter().zip(window) {
            sum += h * x;
        }
        sum
    }

    fn signal(len: usize) -> Vec<Complex32> {
        (0..len)
            .map(|i| {
                let t = i as f32;
                Complex32::new((t * 0.37).sin() + (t * 2.9).cos() * 0.3, (t * 0.011).cos())
            })
            .collect()
    }

    #[test]
    fn agrees_with_the_plain_sum_at_every_length() {
        // Lengths around the lane count, and those of real filters.
        for len in (1..40).chain([303, 605, 1207]) {
            let one_sided: Vec<Complex32> = signal(len).iter().map(|z| z * 0.01).collect();
            let real: Vec<Complex32> = one_sided.iter().map(|z| z.re.into()).collect();
            let window = signal(len + 5)[5..].to_vec();
            for reversed in [one_sided, real] {
                let (fast, slow) = (
                    Kernel::new(&reversed).dot(&window),
                    plain(&reversed, &window),
                );
                assert!(
                    (fast - slow).norm() < 1e-4,
                    "{len} taps: {fast} against {slow}"
                );
            }
        }
    }

    #[test]
    fn real_taps_are_recognised() {
        // A passband centred on zero has real taps, and costs half.
        let centred = kaiser_bandpass(12_000.0, -250.0, 250.0, 150.0, 60.0);
        assert!(matches!(Kernel::new(&centred).coeffs, Coeffs::Real(_)));
        let one_sided = kaiser_bandpass(12_000.0, 100.0, 2800.0, 300.0, 60.0);
        assert!(matches!(
            Kernel::new(&one_sided).coeffs,
            Coeffs::Complex { .. }
        ));
    }

    /// Not a test: prints what a filter costs. Run with
    /// `cargo test --release -p hugin-dsp kernel::tests::timing -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn timing() {
        let input = signal(1 << 16);
        for (name, taps) in [
            (
                "ssb normal",
                kaiser_bandpass(12_000.0, 150.0, 2850.0, 300.0, 60.0),
            ),
            (
                "am normal",
                kaiser_bandpass(24_000.0, -4000.0, 4000.0, 600.0, 60.0),
            ),
            (
                "cw sharp",
                kaiser_bandpass(12_000.0, -250.0, 250.0, 36.0, 60.0),
            ),
        ] {
            let kernel = Kernel::new(&taps);
            let outputs = input.len() - taps.len();
            let time = |f: &dyn Fn(&[Complex32]) -> Complex32| {
                let started = Instant::now();
                let mut sum = Complex32::default();
                for _ in 0..4 {
                    for i in 0..outputs {
                        sum += f(&input[i..i + taps.len()]);
                    }
                }
                std::hint::black_box(sum);
                started.elapsed().as_nanos() as f64 / (4 * outputs) as f64
            };
            let slow = time(&|window| plain(&taps, window));
            let fast = time(&|window| kernel.dot(window));
            println!(
                "{name}: {} taps, {slow:.0} ns per output plain, {fast:.0} ns now, {:.1} times faster",
                taps.len(),
                slow / fast
            );
        }
    }
}
