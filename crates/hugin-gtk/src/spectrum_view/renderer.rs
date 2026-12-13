//! OpenGL drawing of the spectrum plot, the waterfall and the channel
//! markers.
//!
//! Every received row is stored in a ring of texture rows together with the
//! frequency range it covers. The fragment shader looks each pixel up by
//! frequency in the row's own range, so panning and zooming redraw the whole
//! history at once: old rows land in the right place, coarser than new ones
//! after zooming in, and blank where they have no data.
//!
//! Nothing here uses a vertex buffer. The waterfall and the markers are one
//! screen-covering triangle each; the trace's vertices are placed by the
//! vertex shader from their index and the level textures.

use super::colormap;
use super::decay::decay_row;
use super::marker::Marker;
use super::view::View;
use glow::HasContext;
use hugin_proto::SpectrumFrame;

/// Widest row that can be stored, in bins.
pub const TEX_WIDTH: usize = 4096;

/// Rows of history kept.
const RING: usize = 1024;

/// Channels that can be marked at once.
pub const MAX_MARKERS: usize = 8;

/// Half the width of the trace in pixels, before its one-pixel soft edge.
const TRACE_HALF_WIDTH: f32 = 0.2;

/// Shared by the shaders that read levels: stored bytes to dBFS.
const LEVELS: &str = r#"
uniform vec2 u_quant;         // dBFS of level 1, and dB per level
float to_db(float byte_value) {
    return u_quant.x + (byte_value * 255.0 - 1.0) * u_quant.y;
}
"#;

const SCREEN_VERTEX_SHADER: &str = r#"
void main() {
    // One triangle that covers the whole viewport.
    vec2 corner = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
    gl_Position = vec4(corner * 2.0 - 1.0, 0.0, 1.0);
}
"#;

const WATERFALL_FRAGMENT_SHADER: &str = r#"
uniform sampler2D u_levels;   // one byte per bin, one texture row per spectrum row
uniform sampler2D u_meta;     // per row: f_lo, f_hi (relative to the origin), bins, valid
uniform sampler2D u_colormap;
uniform vec2 u_size;          // viewport in pixels
uniform vec2 u_view;          // left and right edge, relative to the origin
uniform vec2 u_db;            // levels shown as weakest and strongest
uniform int u_head;           // texture row of the newest spectrum row
uniform int u_filled;         // spectrum rows stored
uniform int u_ring;           // texture height
uniform float u_plot;         // height of the spectrum plot in pixels

out vec4 frag;

const vec3 BACKGROUND = vec3(0.045, 0.05, 0.065);

void main() {
    float from_top = u_size.y - gl_FragCoord.y;
    if (from_top < u_plot) {
        // The trace is drawn over this as geometry.
        frag = vec4(BACKGROUND, 1.0);
        return;
    }

    // Below the plot, one pixel row per spectrum row, newest at the top.
    frag = vec4(BACKGROUND * 0.6, 1.0);
    int age = int(from_top - u_plot);
    if (age >= u_filled) return;
    int row = (u_head - age + u_ring) % u_ring;
    vec4 meta = texelFetch(u_meta, ivec2(0, row), 0);
    float freq = u_view.x + gl_FragCoord.x * (u_view.y - u_view.x) / u_size.x;
    if (meta.a < 0.5 || freq < meta.x || freq >= meta.y) return;
    int bin = int((freq - meta.x) / (meta.y - meta.x) * meta.z);
    float peak = texelFetch(u_levels, ivec2(bin, row), 0).r;
    if (peak * 255.0 < 0.5) return;
    float strength = clamp((to_db(peak) - u_db.x) / (u_db.y - u_db.x), 0.0, 1.0);
    frag = vec4(texture(u_colormap, vec2(strength, 0.5)).rgb, 1.0);
}
"#;

/// The newest row as a curve through the centres of its bins.
const TRACE_VERTEX_SHADER: &str = r#"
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

const TRACE_FRAGMENT_SHADER: &str = r#"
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

/// Channel markers over everything else: the channel frequency as a line
/// down the whole display, the passband as a tinted band on the plot.
const MARKER_FRAGMENT_SHADER: &str = r#"
uniform vec2 u_size;
uniform vec2 u_view;
uniform float u_plot;
uniform int u_count;
uniform vec4 u_markers[8];    // passband low and high edge, channel frequency, 1 if selected

out vec4 frag;

void main() {
    float hz_per_pixel = (u_view.y - u_view.x) / u_size.x;
    float freq = u_view.x + gl_FragCoord.x * hz_per_pixel;
    bool on_plot = u_size.y - gl_FragCoord.y < u_plot;
    vec4 color = vec4(0.0);
    for (int i = 0; i < u_count; i++) {
        vec4 marker = u_markers[i];
        vec3 tint = marker.w > 0.5 ? vec3(1.0, 0.35, 0.25) : vec3(0.6, 0.6, 0.65);
        if (abs(freq - marker.z) < hz_per_pixel * 0.5) {
            color = vec4(tint, 0.9);
        } else if (on_plot && freq >= marker.x && freq < marker.y && color.a < 0.5) {
            color = vec4(tint, 0.22);
        }
    }
    if (color.a == 0.0) discard;
    frag = color;
}
"#;

/// Frequency range of a stored row, kept in full precision so the texture
/// copy can be rewritten around a new origin.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct RowMeta {
    f_lo: f64,
    f_hi: f64,
    bins: u16,
    valid: bool,
}

/// Compiles and links a vertex and a fragment shader.
///
/// # Safety
/// The GL context must be current.
unsafe fn link(
    gl: &glow::Context,
    header: &str,
    vertex: &str,
    fragment: &str,
) -> Result<glow::Program, String> {
    // SAFETY: plain GL calls on the current context.
    unsafe {
        let program = gl.create_program()?;
        let mut shaders = Vec::new();
        for (kind, source) in [
            (glow::VERTEX_SHADER, vertex),
            (glow::FRAGMENT_SHADER, fragment),
        ] {
            let shader = gl.create_shader(kind)?;
            gl.shader_source(shader, &format!("{header}{LEVELS}{source}"));
            gl.compile_shader(shader);
            if !gl.get_shader_compile_status(shader) {
                return Err(format!(
                    "shader failed to compile: {}",
                    gl.get_shader_info_log(shader)
                ));
            }
            gl.attach_shader(program, shader);
            shaders.push(shader);
        }
        gl.link_program(program);
        if !gl.get_program_link_status(program) {
            return Err(format!(
                "shaders failed to link: {}",
                gl.get_program_info_log(program)
            ));
        }
        for shader in shaders {
            gl.detach_shader(program, shader);
            gl.delete_shader(shader);
        }
        Ok(program)
    }
}

pub struct Renderer {
    gl: glow::Context,
    waterfall_program: glow::Program,
    trace_program: glow::Program,
    marker_program: glow::Program,
    vertex_array: glow::VertexArray,
    levels: glow::Texture,
    meta: glow::Texture,
    colormap: glow::Texture,
    /// One row: what the trace shows, after decay.
    trace: glow::Texture,
    rows: Vec<RowMeta>,
    /// Ring index of the newest row.
    head: usize,
    filled: usize,
    /// Frequencies are handed to the shaders relative to this, because
    /// 32-bit floats cannot hold an absolute radio frequency to the hertz.
    origin_hz: f64,
    /// Displayed level per column of the newest row, in quantised levels.
    shown: Vec<f32>,
    /// The row geometry `shown` belongs to.
    shown_for: RowMeta,
    /// How fast the trace falls after a signal disappears, in dB per second.
    /// Infinite for no decay.
    decay_db_per_s: f32,
    /// Scratch for texture uploads.
    upload: Vec<u8>,
}

impl Renderer {
    /// Must be called with the GL context current.
    pub fn new(gl: glow::Context) -> Result<Renderer, String> {
        // SAFETY: plain GL calls on the current context; every object
        // created here is owned by the returned renderer.
        unsafe {
            let header = if gl.version().is_embedded {
                "#version 300 es\nprecision highp float;\nprecision highp int;\n"
            } else {
                "#version 330 core\n"
            };
            let waterfall_program =
                link(&gl, header, SCREEN_VERTEX_SHADER, WATERFALL_FRAGMENT_SHADER)?;
            let trace_program = link(&gl, header, TRACE_VERTEX_SHADER, TRACE_FRAGMENT_SHADER)?;
            let marker_program = link(&gl, header, SCREEN_VERTEX_SHADER, MARKER_FRAGMENT_SHADER)?;

            let vertex_array = gl.create_vertex_array()?;
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);

            let texture = |filter: u32| -> Result<glow::Texture, String> {
                let texture = gl.create_texture()?;
                gl.bind_texture(glow::TEXTURE_2D, Some(texture));
                for (parameter, value) in [
                    (glow::TEXTURE_MIN_FILTER, filter),
                    (glow::TEXTURE_MAG_FILTER, filter),
                    (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                    (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
                ] {
                    gl.tex_parameter_i32(glow::TEXTURE_2D, parameter, value as i32);
                }
                Ok(texture)
            };
            let allocate =
                |format: u32, width: usize, height: usize, layout: u32, kind: u32, bytes: usize| {
                    gl.tex_image_2d(
                        glow::TEXTURE_2D,
                        0,
                        format as i32,
                        width as i32,
                        height as i32,
                        0,
                        layout,
                        kind,
                        glow::PixelUnpackData::Slice(Some(&vec![0u8; width * height * bytes])),
                    );
                };

            let levels = texture(glow::NEAREST)?;
            allocate(glow::R8, TEX_WIDTH, RING, glow::RED, glow::UNSIGNED_BYTE, 1);
            let trace = texture(glow::NEAREST)?;
            allocate(glow::R8, TEX_WIDTH, 1, glow::RED, glow::UNSIGNED_BYTE, 1);
            let meta = texture(glow::NEAREST)?;
            allocate(glow::RGBA32F, 1, RING, glow::RGBA, glow::FLOAT, 16);

            let colormap = texture(glow::LINEAR)?;
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGB8 as i32,
                256,
                1,
                0,
                glow::RGB,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(&colormap::waterfall())),
            );

            Ok(Renderer {
                gl,
                waterfall_program,
                trace_program,
                marker_program,
                vertex_array,
                levels,
                meta,
                colormap,
                trace,
                rows: vec![RowMeta::default(); RING],
                head: 0,
                filled: 0,
                origin_hz: 0.0,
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

    /// Stores a new row at the top of the waterfall and advances the trace.
    /// Must be called with the GL context current.
    pub fn push_row(&mut self, frame: &SpectrumFrame) {
        let bins = (frame.bins as usize).min(TEX_WIDTH);
        if bins == 0 || !frame.traces.max {
            return;
        }
        if self.filled == 0 {
            self.origin_hz = (frame.f_lo + frame.f_hi) / 2.0;
        }
        let meta = RowMeta {
            f_lo: frame.f_lo,
            f_hi: frame.f_hi,
            bins: bins as u16,
            valid: true,
        };
        self.head = (self.head + 1) % RING;
        self.filled = (self.filled + 1).min(RING);
        self.rows[self.head] = meta;

        let levels = &frame.trace(0)[..bins];
        self.upload.clear();
        self.upload.extend_from_slice(levels);
        self.upload_levels(self.levels, self.head, bins);
        self.upload_meta(self.head);

        // The trace falls back gradually; a different view starts afresh.
        if self.shown_for != meta {
            self.shown.clear();
            self.shown.resize(bins, 0.0);
            self.shown_for = meta;
        }
        let drop_db = self.decay_db_per_s * frame.dur_us as f32 * 1e-6;
        decay_row(&mut self.shown, levels, drop_db / SpectrumFrame::DB_STEP);
        self.upload.clear();
        self.upload
            .extend(self.shown.iter().map(|&shown| shown.round() as u8));
        self.upload_levels(self.trace, 0, bins);
    }

    /// Uploads `bins` levels from `self.upload` to a texture row.
    fn upload_levels(&self, texture: glow::Texture, row: usize, bins: usize) {
        // SAFETY: `upload` holds a byte for each of the `bins` texels.
        unsafe {
            self.gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            self.gl.tex_sub_image_2d(
                glow::TEXTURE_2D,
                0,
                0,
                row as i32,
                bins as i32,
                1,
                glow::RED,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(&self.upload[..bins])),
            );
        }
    }

    fn upload_meta(&self, row: usize) {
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
            self.gl.bind_texture(glow::TEXTURE_2D, Some(self.meta));
            self.gl.tex_sub_image_2d(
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
    fn follow(&mut self, view: View) {
        if (view.center_hz - self.origin_hz).abs() < 4e6 {
            return;
        }
        self.origin_hz = view.center_hz;
        for row in 0..RING {
            if self.rows[row].valid {
                self.upload_meta(row);
            }
        }
    }

    /// Draws into a viewport of this width and height in pixels, with the top
    /// `plot_height` pixels showing the newest row as a trace between the
    /// levels `spectrum_db`, and the waterfall below coloured between the
    /// levels `waterfall_db`. Must be called with the GL context current.
    pub fn draw(
        &mut self,
        view: View,
        (width, height): (i32, i32),
        plot_height: f32,
        spectrum_db: (f32, f32),
        waterfall_db: (f32, f32),
        markers: &[Marker],
    ) {
        self.follow(view);
        let gl = &self.gl;
        let view_lo = (view.f_lo() - self.origin_hz) as f32;
        let view_hi = (view.f_hi() - self.origin_hz) as f32;
        // SAFETY: plain GL calls on objects owned by this renderer.
        unsafe {
            gl.viewport(0, 0, width, height);
            gl.bind_vertex_array(Some(self.vertex_array));
            for (unit, texture) in [self.levels, self.meta, self.colormap, self.trace]
                .into_iter()
                .enumerate()
            {
                gl.active_texture(glow::TEXTURE0 + unit as u32);
                gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            }

            // What every program takes.
            let common = |program: glow::Program| {
                gl.use_program(Some(program));
                let location = |name: &str| gl.get_uniform_location(program, name);
                gl.uniform_2_f32(location("u_size").as_ref(), width as f32, height as f32);
                gl.uniform_2_f32(location("u_view").as_ref(), view_lo, view_hi);
                gl.uniform_2_f32(
                    location("u_quant").as_ref(),
                    SpectrumFrame::DB_FLOOR,
                    SpectrumFrame::DB_STEP,
                );
                gl.uniform_1_f32(location("u_plot").as_ref(), plot_height);
            };

            // Waterfall and plot background.
            let program = self.waterfall_program;
            common(program);
            let location = |name: &str| gl.get_uniform_location(program, name);
            gl.uniform_2_f32(location("u_db").as_ref(), waterfall_db.0, waterfall_db.1);
            gl.uniform_1_i32(location("u_levels").as_ref(), 0);
            gl.uniform_1_i32(location("u_meta").as_ref(), 1);
            gl.uniform_1_i32(location("u_colormap").as_ref(), 2);
            gl.uniform_1_i32(location("u_head").as_ref(), self.head as i32);
            gl.uniform_1_i32(location("u_filled").as_ref(), self.filled as i32);
            gl.uniform_1_i32(location("u_ring").as_ref(), RING as i32);
            gl.draw_arrays(glow::TRIANGLES, 0, 3);

            // The newest row as a curve over the plot area: the fading fill
            // under it, then the line.
            let newest = self.shown_for;
            if newest.valid && newest.bins >= 2 {
                let program = self.trace_program;
                common(program);
                let location = |name: &str| gl.get_uniform_location(program, name);
                gl.uniform_2_f32(location("u_db").as_ref(), spectrum_db.0, spectrum_db.1);
                gl.uniform_1_i32(location("u_trace").as_ref(), 3);
                gl.uniform_4_f32(
                    location("u_row").as_ref(),
                    (newest.f_lo - self.origin_hz) as f32,
                    (newest.f_hi - self.origin_hz) as f32,
                    newest.bins as f32,
                    0.0,
                );
                gl.uniform_1_f32(location("u_half").as_ref(), TRACE_HALF_WIDTH);

                // Nothing may spill onto the waterfall.
                let plot = plot_height as i32;
                gl.enable(glow::SCISSOR_TEST);
                gl.scissor(0, height - plot, width, plot);
                let bins = newest.bins as i32;
                gl.enable(glow::BLEND);
                gl.blend_func_separate(
                    glow::SRC_ALPHA,
                    glow::ONE_MINUS_SRC_ALPHA,
                    glow::ONE,
                    glow::ONE_MINUS_SRC_ALPHA,
                );
                gl.uniform_1_i32(location("u_mode").as_ref(), 0);
                gl.draw_arrays(glow::TRIANGLE_STRIP, 0, bins * 2);
                gl.uniform_1_i32(location("u_mode").as_ref(), 1);
                gl.draw_arrays(glow::TRIANGLES, 0, (bins - 1) * 6);
                gl.disable(glow::BLEND);
                gl.disable(glow::SCISSOR_TEST);
            }

            // Channel markers over plot and waterfall alike.
            if !markers.is_empty() {
                let program = self.marker_program;
                common(program);
                let location = |name: &str| gl.get_uniform_location(program, name);
                let mut packed = [0.0f32; MAX_MARKERS * 4];
                let count = markers.len().min(MAX_MARKERS);
                for (slot, marker) in packed
                    .as_chunks_mut::<4>()
                    .0
                    .iter_mut()
                    .zip(&markers[..count])
                {
                    slot[0] = (marker.low_hz - self.origin_hz) as f32;
                    slot[1] = (marker.high_hz - self.origin_hz) as f32;
                    slot[2] = (marker.center_hz - self.origin_hz) as f32;
                    slot[3] = if marker.selected { 1.0 } else { 0.0 };
                }
                gl.uniform_1_i32(location("u_count").as_ref(), count as i32);
                gl.uniform_4_f32_slice(location("u_markers").as_ref(), &packed);
                gl.enable(glow::BLEND);
                gl.blend_func_separate(
                    glow::SRC_ALPHA,
                    glow::ONE_MINUS_SRC_ALPHA,
                    glow::ONE,
                    glow::ONE_MINUS_SRC_ALPHA,
                );
                gl.draw_arrays(glow::TRIANGLES, 0, 3);
                gl.disable(glow::BLEND);
            }

            gl.bind_vertex_array(None);
            gl.active_texture(glow::TEXTURE0);
            gl.use_program(None);
        }
    }

    /// Frees the GL objects. Must be called with the GL context current.
    pub fn destroy(self) {
        // SAFETY: the objects were created by this renderer and are not used
        // again.
        unsafe {
            for program in [
                self.waterfall_program,
                self.trace_program,
                self.marker_program,
            ] {
                self.gl.delete_program(program);
            }
            self.gl.delete_vertex_array(self.vertex_array);
            for texture in [self.levels, self.meta, self.colormap, self.trace] {
                self.gl.delete_texture(texture);
            }
        }
    }
}
