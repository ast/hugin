use super::frame::Frame;
use super::history::{History, RING};
use super::program::{Common, SCREEN_VERTEX_SHADER, Uniform, link, texture};
use crate::palette::Palette;
use crate::spectrum_view::colormap;
use crate::theme::PLOT_BG;
use glow::HasContext;

/// The waterfall, and the background of the plot above it: every pixel
/// looked up by frequency in the row it belongs to.
const FRAGMENT_SHADER: &str = r#"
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
uniform vec3 u_background;

out vec4 frag;

void main() {
    float from_top = u_size.y - gl_FragCoord.y;
    if (from_top < u_plot) {
        // The trace is drawn over this as geometry.
        frag = vec4(u_background, 1.0);
        return;
    }

    // Below the plot, one pixel row per spectrum row, newest at the top.
    frag = vec4(u_background, 1.0);
    int age = int(from_top - u_plot);
    if (age >= u_filled) return;
    int row = (u_head - age + u_ring) % u_ring;
    vec4 meta = texelFetch(u_meta, ivec2(0, row), 0);
    float freq = u_view.x + gl_FragCoord.x * (u_view.y - u_view.x) / u_size.x;
    if (meta.a < 0.5 || freq < meta.x || freq >= meta.y) return;
    float hz_per_bin = (meta.y - meta.x) / meta.z;
    float at = (freq - meta.x) / hz_per_bin;
    float peak = texelFetch(u_levels, ivec2(int(at), row), 0).r;
    if (peak * 255.0 < 0.5) return;
    // Where a bin is wider than a pixel, the level between two bins is
    // between theirs: what the trace above draws as a line.
    if (hz_per_bin * u_size.x > u_view.y - u_view.x) {
        float between = at - 0.5;
        int left = int(floor(between));
        int last = int(meta.z) - 1;
        float low = texelFetch(u_levels, ivec2(clamp(left, 0, last), row), 0).r;
        float high = texelFetch(u_levels, ivec2(clamp(left + 1, 0, last), row), 0).r;
        if (low * 255.0 >= 0.5 && high * 255.0 >= 0.5) peak = mix(low, high, between - float(left));
    }
    float strength = clamp((to_db(peak) - u_db.x) / (u_db.y - u_db.x), 0.0, 1.0);
    frag = vec4(texture(u_colormap, vec2(strength, 0.5)).rgb, 1.0);
}
"#;

/// Draws the waterfall from the history, and the plot's background.
pub struct Waterfall {
    program: glow::Program,
    common: Common,
    db: Uniform,
    head: Uniform,
    filled: Uniform,
    colormap: glow::Texture,
}

impl Waterfall {
    /// # Safety
    /// The GL context must be current.
    pub unsafe fn new(gl: &glow::Context) -> Result<Waterfall, String> {
        // SAFETY: plain GL calls on the current context.
        unsafe {
            let program = link(gl, SCREEN_VERTEX_SHADER, FRAGMENT_SHADER)?;
            let uniform = |name: &str| gl.get_uniform_location(program, name);
            // Which texture is where, and how long the ring is, never
            // change: said once.
            gl.use_program(Some(program));
            gl.uniform_1_i32(uniform("u_levels").as_ref(), 0);
            gl.uniform_1_i32(uniform("u_meta").as_ref(), 1);
            gl.uniform_1_i32(uniform("u_colormap").as_ref(), 2);
            gl.uniform_1_i32(uniform("u_ring").as_ref(), RING as i32);
            gl.uniform_3_f32_slice(uniform("u_background").as_ref(), &PLOT_BG.array());

            let colormap = texture(gl, glow::LINEAR)?;
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGB8 as i32,
                256,
                1,
                0,
                glow::RGB,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(&colormap::waterfall(Palette::default()))),
            );
            Ok(Waterfall {
                program,
                common: Common::of(gl, program),
                db: uniform("u_db"),
                head: uniform("u_head"),
                filled: uniform("u_filled"),
                colormap,
            })
        }
    }

    /// Colours the waterfall, all of its history at once, in `palette`.
    ///
    /// # Safety
    /// The GL context must be current.
    pub unsafe fn set_palette(&self, gl: &glow::Context, palette: Palette) {
        // SAFETY: the texture is this pass's, 256 texels of three bytes.
        unsafe {
            gl.bind_texture(glow::TEXTURE_2D, Some(self.colormap));
            gl.tex_sub_image_2d(
                glow::TEXTURE_2D,
                0,
                0,
                0,
                256,
                1,
                glow::RGB,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(&colormap::waterfall(palette))),
            );
        }
    }

    /// Draws the history coloured between the levels `db`.
    ///
    /// # Safety
    /// The GL context must be current.
    pub unsafe fn draw(
        &self,
        gl: &glow::Context,
        frame: &Frame,
        history: &History,
        db: (f32, f32),
    ) {
        // SAFETY: plain GL calls on objects owned by this pass and by the
        // history.
        unsafe {
            for (unit, texture) in [history.levels, history.meta, self.colormap]
                .into_iter()
                .enumerate()
            {
                gl.active_texture(glow::TEXTURE0 + unit as u32);
                gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            }
            self.common.begin(gl, self.program, frame);
            gl.uniform_2_f32(self.db.as_ref(), db.0, db.1);
            gl.uniform_1_i32(self.head.as_ref(), history.head as i32);
            gl.uniform_1_i32(self.filled.as_ref(), history.filled as i32);
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
        }
    }

    /// # Safety
    /// The GL context must be current.
    pub unsafe fn destroy(&self, gl: &glow::Context) {
        // SAFETY: the objects are this pass's and not used again.
        unsafe {
            gl.delete_program(self.program);
            gl.delete_texture(self.colormap);
        }
    }
}
