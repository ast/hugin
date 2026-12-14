use super::program::{allocate, texture, upload_row};
use crate::spectrum_view::view::View;
use glow::HasContext;

/// Widest row that can be stored, in bins.
pub const TEX_WIDTH: usize = 4096;

/// Rows of history kept.
pub const RING: usize = 1024;

/// Frequency range of a stored row, kept in full precision so the texture
/// copy can be rewritten around a new origin.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RowMeta {
    pub f_lo: f64,
    pub f_hi: f64,
    pub bins: u16,
    pub valid: bool,
}

/// The rows received, newest first: a ring of texture rows with the
/// levels, and beside it the frequency range each row covers. Kept on the
/// GPU, so that panning and zooming redraw the whole history at once
/// without anything being sent again.
pub struct History {
    /// One byte per bin, one texture row per spectrum row.
    pub levels: glow::Texture,
    /// Per row: its frequency range relative to the origin, its bins, and
    /// whether it holds anything.
    pub meta: glow::Texture,
    rows: Vec<RowMeta>,
    /// Ring index of the newest row.
    pub head: usize,
    pub filled: usize,
    /// What the frequencies in `meta` are relative to.
    pub origin_hz: f64,
}

impl History {
    /// # Safety
    /// The GL context must be current.
    pub unsafe fn new(gl: &glow::Context) -> Result<History, String> {
        // SAFETY: plain GL calls on the current context.
        unsafe {
            let levels = texture(gl, glow::NEAREST)?;
            allocate(
                gl,
                glow::R8,
                (TEX_WIDTH, RING),
                (glow::RED, glow::UNSIGNED_BYTE, 1),
            );
            let meta = texture(gl, glow::NEAREST)?;
            allocate(gl, glow::RGBA32F, (1, RING), (glow::RGBA, glow::FLOAT, 16));
            Ok(History {
                levels,
                meta,
                rows: vec![RowMeta::default(); RING],
                head: 0,
                filled: 0,
                origin_hz: 0.0,
            })
        }
    }

    /// Stores a row as the newest.
    ///
    /// # Safety
    /// The GL context must be current; `levels` is no longer than
    /// `TEX_WIDTH`.
    pub unsafe fn push(&mut self, gl: &glow::Context, meta: RowMeta, levels: &[u8]) {
        if self.filled == 0 {
            self.origin_hz = (meta.f_lo + meta.f_hi) / 2.0;
        }
        self.head = (self.head + 1) % RING;
        self.filled = (self.filled + 1).min(RING);
        self.rows[self.head] = meta;
        // SAFETY: as the caller promises.
        unsafe {
            upload_row(gl, self.levels, self.head, levels);
            self.upload_meta(gl, self.head);
        }
    }

    unsafe fn upload_meta(&self, gl: &glow::Context, row: usize) {
        let meta = self.rows[row];
        let values = [
            (meta.f_lo - self.origin_hz) as f32,
            (meta.f_hi - self.origin_hz) as f32,
            meta.bins as f32,
            if meta.valid { 1.0 } else { 0.0 },
        ];
        let bytes: Vec<u8> = values
            .iter()
            .flat_map(|value| value.to_ne_bytes())
            .collect();
        // SAFETY: 16 bytes for one RGBA32F texel.
        unsafe {
            gl.bind_texture(glow::TEXTURE_2D, Some(self.meta));
            gl.tex_sub_image_2d(
                glow::TEXTURE_2D,
                0,
                0,
                row as i32,
                1,
                1,
                glow::RGBA,
                glow::FLOAT,
                glow::PixelUnpackData::Slice(Some(&bytes)),
            );
        }
    }

    /// Moves the origin when the view has wandered so far from it that
    /// 32-bit floats would lose sub-bin precision.
    ///
    /// # Safety
    /// The GL context must be current.
    pub unsafe fn follow(&mut self, gl: &glow::Context, view: View) {
        if (view.center_hz - self.origin_hz).abs() < 4e6 {
            return;
        }
        self.origin_hz = view.center_hz;
        for row in 0..RING {
            if self.rows[row].valid {
                // SAFETY: as the caller promises.
                unsafe { self.upload_meta(gl, row) };
            }
        }
    }

    /// # Safety
    /// The GL context must be current.
    pub unsafe fn destroy(&self, gl: &glow::Context) {
        // SAFETY: the textures are this history's and not used again.
        unsafe {
            gl.delete_texture(self.levels);
            gl.delete_texture(self.meta);
        }
    }
}
