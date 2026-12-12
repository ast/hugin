//! OpenGL drawing of the spectrum plot and the waterfall.
//!
//! Every received row is stored in a ring of texture rows together with the
//! frequency range it covers. The fragment shader looks each pixel up by
//! frequency in the row's own range, so panning and zooming redraw the whole
//! history at once: old rows land in the right place, coarser than new ones
//! after zooming in, and blank where they have no data.

use crate::colormap;
use crate::view::View;
use glow::HasContext;
use hugin_proto::SpectrumFrame;

/// Widest row that can be stored, in bins.
pub const TEX_WIDTH: usize = 4096;

/// Rows of history kept.
const RING: usize = 1024;

const VERTEX_SHADER: &str = r#"
void main() {
    // One triangle that covers the whole viewport.
    vec2 corner = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
    gl_Position = vec4(corner * 2.0 - 1.0, 0.0, 1.0);
}
"#;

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

out vec4 frag;

const float NONE = -1000.0;
const vec3 BACKGROUND = vec3(0.045, 0.05, 0.065);

// Level in dBFS of a stored row at a frequency, or NONE.
float level(int row, float freq) {
    vec4 meta = texelFetch(u_meta, ivec2(0, row), 0);
    if (meta.a < 0.5 || freq < meta.x || freq >= meta.y) return NONE;
    int bin = int((freq - meta.x) / (meta.y - meta.x) * meta.z);
    float value = texelFetch(u_levels, ivec2(bin, row), 0).r * 255.0;
    if (value < 0.5) return NONE;
    return -150.0 + (value - 1.0) * 0.6;
}

void main() {
    float hz_per_pixel = (u_view.y - u_view.x) / u_size.x;
    float freq = u_view.x + gl_FragCoord.x * hz_per_pixel;
    float from_top = u_size.y - gl_FragCoord.y;

    if (from_top < u_plot) {
        vec3 color = BACKGROUND;
        float here = u_filled > 0 ? level(u_head, freq) : NONE;
        if (here > NONE) {
            float left = level(u_head, freq - hz_per_pixel);
            float right = level(u_head, freq + hz_per_pixel);
            float low = min(here, min(left > NONE ? left : here, right > NONE ? right : here));
            float high = max(here, max(left, right));
            float db_per_pixel = (u_db.y - u_db.x) / u_plot;
            float db = mix(u_db.y, u_db.x, from_top / u_plot);
            if (db < here) color = vec3(0.07, 0.17, 0.26);
            // The trace spans from each pixel's level to its neighbours', so
            // that steep edges stay connected.
            if (db >= low - db_per_pixel && db <= high + db_per_pixel) color = vec3(0.55, 0.85, 1.0);
        }
        frag = vec4(color, 1.0);
        return;
    }

    // Below the plot, one pixel row per spectrum row, newest at the top.
    int age = int(from_top - u_plot);
    float found = NONE;
    if (age < u_filled) {
        int row = (u_head - age + u_ring) % u_ring;
        found = level(row, freq);
    }
    if (found > NONE) {
        float strength = clamp((found - u_db.x) / (u_db.y - u_db.x), 0.0, 1.0);
        frag = vec4(texture(u_colormap, vec2(strength, 0.5)).rgb, 1.0);
    } else {
        frag = vec4(BACKGROUND * 0.6, 1.0);
    }
}
"#;

/// Frequency range of a stored row, kept in full precision so the texture
/// copy can be rewritten around a new origin.
#[derive(Debug, Clone, Copy, Default)]
struct RowMeta {
    f_lo: f64,
    f_hi: f64,
    bins: u16,
    valid: bool,
}

pub struct Renderer {
    gl: glow::Context,
    program: glow::Program,
    vertex_array: glow::VertexArray,
    levels: glow::Texture,
    meta: glow::Texture,
    colormap: glow::Texture,
    rows: Vec<RowMeta>,
    /// Ring index of the newest row.
    head: usize,
    filled: usize,
    /// Frequencies are handed to the shader relative to this, because 32-bit
    /// floats cannot hold an absolute radio frequency to the hertz.
    origin_hz: f64,
}

impl Renderer {
    /// Must be called with the GL context current.
    pub fn new(gl: glow::Context) -> Result<Renderer, String> {
        // SAFETY: plain GL calls on the current context; every object
        // created here is owned by the returned renderer.
        unsafe {
            let embedded = gl.version().is_embedded;
            let header = if embedded {
                "#version 300 es\nprecision highp float;\nprecision highp int;\n"
            } else {
                "#version 330 core\n"
            };

            let program = gl.create_program()?;
            let mut shaders = Vec::new();
            for (kind, source) in [
                (glow::VERTEX_SHADER, VERTEX_SHADER),
                (glow::FRAGMENT_SHADER, FRAGMENT_SHADER),
            ] {
                let shader = gl.create_shader(kind)?;
                gl.shader_source(shader, &format!("{header}{source}"));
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

            let levels = texture(glow::NEAREST)?;
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::R8 as i32,
                TEX_WIDTH as i32,
                RING as i32,
                0,
                glow::RED,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(&vec![0u8; TEX_WIDTH * RING])),
            );

            let meta = texture(glow::NEAREST)?;
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA32F as i32,
                1,
                RING as i32,
                0,
                glow::RGBA,
                glow::FLOAT,
                glow::PixelUnpackData::Slice(Some(&vec![0u8; RING * 16])),
            );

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
                program,
                vertex_array,
                levels,
                meta,
                colormap,
                rows: vec![RowMeta::default(); RING],
                head: 0,
                filled: 0,
                origin_hz: 0.0,
            })
        }
    }

    /// Stores a new row at the top of the waterfall. Must be called with the
    /// GL context current.
    pub fn push_row(&mut self, frame: &SpectrumFrame) {
        let bins = (frame.bins as usize).min(TEX_WIDTH);
        if bins == 0 {
            return;
        }
        if self.filled == 0 {
            self.origin_hz = (frame.f_lo + frame.f_hi) / 2.0;
        }
        self.head = (self.head + 1) % RING;
        self.filled = (self.filled + 1).min(RING);
        self.rows[self.head] = RowMeta {
            f_lo: frame.f_lo,
            f_hi: frame.f_hi,
            bins: bins as u16,
            valid: true,
        };

        // SAFETY: the slices are as long as the regions they are uploaded to.
        unsafe {
            self.gl.bind_texture(glow::TEXTURE_2D, Some(self.levels));
            self.gl.tex_sub_image_2d(
                glow::TEXTURE_2D,
                0,
                0,
                self.head as i32,
                bins as i32,
                1,
                glow::RED,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(&frame.trace(0)[..bins])),
            );
        }
        self.upload_meta(self.head);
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

    /// Draws into a viewport of `width` by `height` pixels, with the top
    /// `plot_height` pixels showing the newest row as a trace. Must be called
    /// with the GL context current.
    pub fn draw(&mut self, view: View, width: i32, height: i32, plot_height: f32, db: (f32, f32)) {
        self.follow(view);
        let gl = &self.gl;
        // SAFETY: plain GL calls on objects owned by this renderer.
        unsafe {
            gl.viewport(0, 0, width, height);
            gl.use_program(Some(self.program));
            for (unit, (name, texture)) in [
                ("u_levels", self.levels),
                ("u_meta", self.meta),
                ("u_colormap", self.colormap),
            ]
            .into_iter()
            .enumerate()
            {
                gl.active_texture(glow::TEXTURE0 + unit as u32);
                gl.bind_texture(glow::TEXTURE_2D, Some(texture));
                gl.uniform_1_i32(
                    gl.get_uniform_location(self.program, name).as_ref(),
                    unit as i32,
                );
            }
            let location = |name: &str| gl.get_uniform_location(self.program, name);
            gl.uniform_2_f32(location("u_size").as_ref(), width as f32, height as f32);
            gl.uniform_2_f32(
                location("u_view").as_ref(),
                (view.f_lo() - self.origin_hz) as f32,
                (view.f_hi() - self.origin_hz) as f32,
            );
            gl.uniform_2_f32(location("u_db").as_ref(), db.0, db.1);
            gl.uniform_1_i32(location("u_head").as_ref(), self.head as i32);
            gl.uniform_1_i32(location("u_filled").as_ref(), self.filled as i32);
            gl.uniform_1_i32(location("u_ring").as_ref(), RING as i32);
            gl.uniform_1_f32(location("u_plot").as_ref(), plot_height);

            gl.bind_vertex_array(Some(self.vertex_array));
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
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
            self.gl.delete_program(self.program);
            self.gl.delete_vertex_array(self.vertex_array);
            for texture in [self.levels, self.meta, self.colormap] {
                self.gl.delete_texture(texture);
            }
        }
    }
}
