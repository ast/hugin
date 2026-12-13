use num_complex::Complex32;

/// A sample that is one or more `f32` side by side: a real one, or a complex
/// one as its two parts.
///
/// Filters with real taps do the same to every part of a sample. Working on
/// the parts as one long run of `f32` is what lets the compiler use vector
/// instructions; with complex numbers as such it handles them one at a time.
pub trait Sample: Copy + Default + Send {
    fn floats(samples: &[Self]) -> &[f32];

    fn floats_mut(samples: &mut [Self]) -> &mut [f32];
}

impl Sample for f32 {
    fn floats(samples: &[f32]) -> &[f32] {
        samples
    }

    fn floats_mut(samples: &mut [f32]) -> &mut [f32] {
        samples
    }
}

impl Sample for Complex32 {
    fn floats(samples: &[Complex32]) -> &[f32] {
        // SAFETY: `Complex32` is `repr(C)` with two `f32` fields, so a
        // slice of them is a slice of twice as many `f32`.
        unsafe { std::slice::from_raw_parts(samples.as_ptr() as *const f32, samples.len() * 2) }
    }

    fn floats_mut(samples: &mut [Complex32]) -> &mut [f32] {
        // SAFETY: as in `floats`; the borrow is exclusive.
        unsafe {
            std::slice::from_raw_parts_mut(samples.as_mut_ptr() as *mut f32, samples.len() * 2)
        }
    }
}
