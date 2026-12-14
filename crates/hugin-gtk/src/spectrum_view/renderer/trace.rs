use super::frame::Frame;
use super::history::{RowMeta, TEX_WIDTH};
use super::program::{Common, Uniform, allocate, blend_over, link, texture, upload_row};
use crate::spectrum_view::decay::decay_row;
use glow::HasContext;
use hugin_proto::SpectrumFrame;

/// Half the width of the trace in pixels, before its one-pixel soft edge.
const HALF_WIDTH: f32 = 0.2;

/// The texture unit the trace's levels are read from.
const UNIT: u32 = 3;

/// The newest row as a curve through the centres of its bins. The
/// vertices are placed from their index and the level texture: there is
/// no vertex buffer.
const VERTEX_SHADER: &str = r#"
uniform sampler2D u_trace;    // one row: the displayed level in red
uniform vec4 u_row;           // f_lo, f_hi (relative to the origin), bins, unused
uniform vec2 u_size;
uniform vec2 u_view;
uniform vec2 u_db;
uniform float u_plot;
uniform int u_mode;           // 0: the fill under the curve, 1: the curve
uniform float u_half;         // half the line width in pixels

out float v_across;           // signed distance from the centre of the line
out float v_valid;

// Position in pixels (origin bottom left) of the point for bin `k`.
vec2 point(int k, out float valid) {
    k = clamp(k, 0, int(u_row.z) - 1);
    float level = texelFetch(u_trace, ivec2(k, 0), 0).r;
    valid = level * 255.0 < 0.5 ? 0.0 : 1.0;
    float freq = u_row.x + (float(k) + 0.5) / u_row.z * (u_row.y - u_row.x);
    float x = (freq - u_view.x) / (u_view.y - u_view.x) * u_size.x;
    float from_top = clamp((u_db.y - to_db(level)) / (u_db.y - u_db.x), 0.0, 1.0) * u_plot;
    return vec2(x, u_size.y - from_top);
}

void main() {
    vec2 position;
    if (u_mode == 1) {
        // Separate quads, one per segment between neighbouring bins, each
        // squared off along its own direction. That keeps the width the
        // same at any slope, which a shared-corner strip does not.
        int segment = gl_VertexID / 6;
        int corner = gl_VertexID % 6;
        bool far_end = corner == 2 || corner == 3 || corner == 5;
        float side = (corner == 1 || corner == 4 || corner == 5) ? 1.0 : -1.0;

        float valid_from, valid_to;
        vec2 from = point(segment, valid_from);
        vec2 to = point(segment + 1, valid_to);
        vec2 along = normalize(to - from + vec2(1e-4, 0.0));
        vec2 across = vec2(-along.y, along.x);
        // Run a little past each end so that neighbouring quads overlap at
        // the joint instead of leaving a notch.
        vec2 end = far_end ? to + along * u_half : from - along * u_half;
        float reach = (u_half + 1.0) * side;
        position = end + across * reach;
        v_across = reach;
        v_valid = min(valid_from, valid_to);
    } else {
        // A strip with two vertices per bin: one on the curve, one straight
        // below it on the plot's floor.
        float valid;
        vec2 here = point(gl_VertexID / 2, valid);
        bool on_curve = (gl_VertexID & 1) == 0;
        position = vec2(here.x, on_curve ? here.y : u_size.y - u_plot);
        v_across = 0.0;
        v_valid = valid;
    }
    gl_Position = vec4(position / u_size * 2.0 - 1.0, 0.0, 1.0);
}
"#;

const FRAGMENT_SHADER: &str = r#"
uniform int u_mode;
uniform float u_half;
uniform vec2 u_size;
uniform float u_plot;
in float v_across;
in float v_valid;
out vec4 frag;

const vec3 TRACE = vec3(0.62, 0.88, 1.0);

void main() {
    // Leave gaps where the receiver has no data.
    if (v_valid < 0.999) discard;
    if (u_mode == 0) {
        // One gradient over the whole plot, from faint at the floor to
        // stronger at the top, which the curve cuts off. It depends only on
        // height, so neighbouring columns always match; a fade measured
        // from the curve would differ column by column and show as streaks.
        float height = clamp((gl_FragCoord.y - (u_size.y - u_plot)) / u_plot, 0.0, 1.0);
        frag = vec4(TRACE * 0.75, 0.08 + 0.34 * height);
    } else {
        // Fade out over the last pixel on each side.
        float coverage = 1.0 - smoothstep(u_half, u_half + 1.0, abs(v_across));
        frag = vec4(TRACE, coverage);
    }
}
"#;

/// Draws the newest row as a curve over the plot, with a fading fill
/// under it, and keeps what the curve shows: the row, falling back
/// gradually where signals have gone.
pub struct Trace {
    program: glow::Program,
    common: Common,
    db: Uniform,
    row: Uniform,
    mode: Uniform,
    /// One row: what the trace shows, after decay.
    texture: glow::Texture,
    /// Displayed level per bin of the newest row, in quantised levels.
    shown: Vec<f32>,
    /// The row geometry `shown` belongs to.
    shown_for: RowMeta,
    /// How fast the trace falls after a signal disappears, in dB per second.
    /// Infinite for no decay.
    decay_db_per_s: f32,
    /// Scratch for the upload.
    upload: Vec<u8>,
}

impl Trace {
    /// # Safety
    /// The GL context must be current.
    pub unsafe fn new(gl: &glow::Context) -> Result<Trace, String> {
        // SAFETY: plain GL calls on the current context.
        unsafe {
            let program = link(gl, VERTEX_SHADER, FRAGMENT_SHADER)?;
            let uniform = |name: &str| gl.get_uniform_location(program, name);
            // What never changes is said once.
            gl.use_program(Some(program));
            gl.uniform_1_i32(uniform("u_trace").as_ref(), UNIT as i32);
            gl.uniform_1_f32(uniform("u_half").as_ref(), HALF_WIDTH);

            let texture = texture(gl, glow::NEAREST)?;
            allocate(
                gl,
                glow::R8,
                (TEX_WIDTH, 1),
                (glow::RED, glow::UNSIGNED_BYTE, 1),
            );
            Ok(Trace {
                program,
                common: Common::of(gl, program),
                db: uniform("u_db"),
                row: uniform("u_row"),
                mode: uniform("u_mode"),
                texture,
                shown: Vec::new(),
                shown_for: RowMeta::default(),
                decay_db_per_s: f32::INFINITY,
                upload: Vec::new(),
            })
        }
    }

    /// Sets how fast the trace falls after a signal disappears, in dB per
    /// second; `None` shows every row as it is.
    pub fn set_decay(&mut self, db_per_s: Option<f32>) {
        self.decay_db_per_s = db_per_s.unwrap_or(f32::INFINITY);
    }

    /// Takes in a new row: the trace rises to it at once and falls back
    /// to it gradually. A row of another geometry starts afresh.
    ///
    /// # Safety
    /// The GL context must be current; `levels` is no longer than
    /// `TEX_WIDTH`.
    pub unsafe fn push(&mut self, gl: &glow::Context, meta: RowMeta, levels: &[u8], dur_us: u32) {
        if self.shown_for != meta {
            self.shown.clear();
            self.shown.resize(levels.len(), 0.0);
            self.shown_for = meta;
        }
        let drop_db = self.decay_db_per_s * dur_us as f32 * 1e-6;
        decay_row(&mut self.shown, levels, drop_db / SpectrumFrame::DB_STEP);
        self.upload.clear();
        self.upload
            .extend(self.shown.iter().map(|&shown| shown.round() as u8));
        // SAFETY: as the caller promises.
        unsafe { upload_row(gl, self.texture, 0, &self.upload) };
    }

    /// Draws the trace over the plot, between the levels `db`.
    ///
    /// # Safety
    /// The GL context must be current.
    pub unsafe fn draw(&self, gl: &glow::Context, frame: &Frame, db: (f32, f32)) {
        let newest = self.shown_for;
        if !newest.valid || newest.bins < 2 {
            return;
        }
        // SAFETY: plain GL calls on objects owned by this pass.
        unsafe {
            gl.active_texture(glow::TEXTURE0 + UNIT);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.texture));
            self.common.begin(gl, self.program, frame);
            gl.uniform_2_f32(self.db.as_ref(), db.0, db.1);
            gl.uniform_4_f32(
                self.row.as_ref(),
                frame.relative(newest.f_lo),
                frame.relative(newest.f_hi),
                newest.bins as f32,
                0.0,
            );

            // Nothing may spill onto the waterfall.
            let plot = frame.plot_height as i32;
            gl.enable(glow::SCISSOR_TEST);
            gl.scissor(0, frame.height - plot, frame.width, plot);
            blend_over(gl);
            let bins = newest.bins as i32;
            // The fading fill under the curve, then the curve.
            gl.uniform_1_i32(self.mode.as_ref(), 0);
            gl.draw_arrays(glow::TRIANGLE_STRIP, 0, bins * 2);
            gl.uniform_1_i32(self.mode.as_ref(), 1);
            gl.draw_arrays(glow::TRIANGLES, 0, (bins - 1) * 6);
            gl.disable(glow::BLEND);
            gl.disable(glow::SCISSOR_TEST);
        }
    }

    /// # Safety
    /// The GL context must be current.
    pub unsafe fn destroy(&self, gl: &glow::Context) {
        // SAFETY: the objects are this pass's and not used again.
        unsafe {
            gl.delete_program(self.program);
            gl.delete_texture(self.texture);
        }
    }
}
