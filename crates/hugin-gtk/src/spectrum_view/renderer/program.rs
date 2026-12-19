//! What the passes share of OpenGL: compiling shaders, the settings every
//! shader takes, and textures.

use super::frame::Frame;
use glow::HasContext;
use hugin_proto::SpectrumFrame;

/// Shared by the shaders that read levels: stored bytes to dBFS.
const LEVELS: &str = r#"
uniform vec2 u_quant;         // dBFS of level 1, and dB per level
float to_db(float byte_value) {
    return u_quant.x + (byte_value * 255.0 - 1.0) * u_quant.y;
}
"#;

/// One triangle that covers the whole viewport: for passes that work out
/// every pixel in the fragment shader.
pub const SCREEN_VERTEX_SHADER: &str = r#"
void main() {
    vec2 corner = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
    gl_Position = vec4(corner * 2.0 - 1.0, 0.0, 1.0);
}
"#;

/// Compiles and links a vertex and a fragment shader.
///
/// # Safety
/// The GL context must be current.
pub unsafe fn link(
    gl: &glow::Context,
    vertex: &str,
    fragment: &str,
) -> Result<glow::Program, String> {
    let header = if gl.version().is_embedded {
        "#version 300 es\nprecision highp float;\nprecision highp int;\n"
    } else {
        "#version 330 core\n"
    };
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

/// Where a shader's setting is, found once when the shader is linked: no
/// names are looked up while drawing.
pub type Uniform = Option<glow::UniformLocation>;

/// The settings every pass takes: the frame's size, the frequencies
/// across it, the height of the plot, how many device pixels there are
/// to a pixel of the layers above, and how levels are stored.
pub struct Common {
    size: Uniform,
    view: Uniform,
    plot: Uniform,
    scale: Uniform,
    quant: Uniform,
}

impl Common {
    /// # Safety
    /// The GL context must be current.
    pub unsafe fn of(gl: &glow::Context, program: glow::Program) -> Common {
        // SAFETY: plain GL calls on the current context.
        unsafe {
            Common {
                size: gl.get_uniform_location(program, "u_size"),
                view: gl.get_uniform_location(program, "u_view"),
                plot: gl.get_uniform_location(program, "u_plot"),
                scale: gl.get_uniform_location(program, "u_scale"),
                quant: gl.get_uniform_location(program, "u_quant"),
            }
        }
    }

    /// Makes `program` the one in use and tells it of the frame.
    ///
    /// # Safety
    /// The GL context must be current.
    pub unsafe fn begin(&self, gl: &glow::Context, program: glow::Program, frame: &Frame) {
        // SAFETY: plain GL calls on the current context.
        unsafe {
            gl.use_program(Some(program));
            gl.uniform_2_f32(self.size.as_ref(), frame.width as f32, frame.height as f32);
            gl.uniform_2_f32(
                self.view.as_ref(),
                frame.relative(frame.view.f_lo()),
                frame.relative(frame.view.f_hi()),
            );
            gl.uniform_1_f32(self.plot.as_ref(), frame.plot_height);
            gl.uniform_1_f32(self.scale.as_ref(), frame.scale);
            gl.uniform_2_f32(
                self.quant.as_ref(),
                SpectrumFrame::DB_FLOOR,
                SpectrumFrame::DB_STEP,
            );
        }
    }
}

/// A texture that is neither repeated nor mip-mapped, left bound.
///
/// # Safety
/// The GL context must be current.
pub unsafe fn texture(gl: &glow::Context, filter: u32) -> Result<glow::Texture, String> {
    // SAFETY: plain GL calls on the current context.
    unsafe {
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
    }
}

/// Gives the bound texture its size, zeroed. `bytes` is the size of a
/// texel.
///
/// # Safety
/// The GL context must be current.
pub unsafe fn allocate(
    gl: &glow::Context,
    format: u32,
    (width, height): (usize, usize),
    (layout, kind, bytes): (u32, u32, usize),
) {
    // SAFETY: the slice holds `bytes` for every texel.
    unsafe {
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
    }
}

/// Writes one byte a texel into a row of a one-byte texture.
///
/// # Safety
/// The GL context must be current, and the texture at least as wide as
/// `levels` is long.
pub unsafe fn upload_row(gl: &glow::Context, texture: glow::Texture, row: usize, levels: &[u8]) {
    // SAFETY: a byte for each texel written.
    unsafe {
        gl.bind_texture(glow::TEXTURE_2D, Some(texture));
        gl.tex_sub_image_2d(
            glow::TEXTURE_2D,
            0,
            0,
            row as i32,
            levels.len() as i32,
            1,
            glow::RED,
            glow::UNSIGNED_BYTE,
            glow::PixelUnpackData::Slice(Some(levels)),
        );
    }
}

/// Draws what follows over what is there, by its alpha.
///
/// # Safety
/// The GL context must be current.
pub unsafe fn blend_over(gl: &glow::Context) {
    // SAFETY: plain GL calls on the current context.
    unsafe {
        gl.enable(glow::BLEND);
        gl.blend_func_separate(
            glow::SRC_ALPHA,
            glow::ONE_MINUS_SRC_ALPHA,
            glow::ONE,
            glow::ONE_MINUS_SRC_ALPHA,
        );
    }
}
