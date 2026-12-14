use super::frame::Frame;
use super::program::{Common, SCREEN_VERTEX_SHADER, Uniform, blend_over, link};
use crate::spectrum_view::marker::Marker;
use glow::HasContext;

/// Channels that can be marked at once.
pub const MAX_MARKERS: usize = 8;

/// Channel markers over everything else: the channel frequency as a line
/// down the whole display, the passband as a tinted band on the plot.
const FRAGMENT_SHADER: &str = r#"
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

/// Draws the channels: where each is tuned and what it lets through.
pub struct Markers {
    program: glow::Program,
    common: Common,
    count: Uniform,
    markers: Uniform,
}

impl Markers {
    /// # Safety
    /// The GL context must be current.
    pub unsafe fn new(gl: &glow::Context) -> Result<Markers, String> {
        // SAFETY: plain GL calls on the current context.
        unsafe {
            let program = link(gl, SCREEN_VERTEX_SHADER, FRAGMENT_SHADER)?;
            Ok(Markers {
                program,
                common: Common::of(gl, program),
                count: gl.get_uniform_location(program, "u_count"),
                markers: gl.get_uniform_location(program, "u_markers"),
            })
        }
    }

    /// Draws the first `MAX_MARKERS` of `markers` over plot and waterfall.
    ///
    /// # Safety
    /// The GL context must be current.
    pub unsafe fn draw(&self, gl: &glow::Context, frame: &Frame, markers: &[Marker]) {
        if markers.is_empty() {
            return;
        }
        let mut packed = [0.0f32; MAX_MARKERS * 4];
        let count = markers.len().min(MAX_MARKERS);
        for (slot, marker) in packed
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(&markers[..count])
        {
            slot[0] = frame.relative(marker.low_hz);
            slot[1] = frame.relative(marker.high_hz);
            slot[2] = frame.relative(marker.center_hz);
            slot[3] = if marker.selected { 1.0 } else { 0.0 };
        }
        // SAFETY: plain GL calls on objects owned by this pass.
        unsafe {
            self.common.begin(gl, self.program, frame);
            gl.uniform_1_i32(self.count.as_ref(), count as i32);
            gl.uniform_4_f32_slice(self.markers.as_ref(), &packed);
            blend_over(gl);
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            gl.disable(glow::BLEND);
        }
    }

    /// # Safety
    /// The GL context must be current.
    pub unsafe fn destroy(&self, gl: &glow::Context) {
        // SAFETY: the program is this pass's and not used again.
        unsafe { gl.delete_program(self.program) };
    }
}
