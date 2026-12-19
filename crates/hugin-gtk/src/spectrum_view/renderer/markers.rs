use super::frame::Frame;
use super::program::{Common, SCREEN_VERTEX_SHADER, Uniform, blend_over, link};
use crate::spectrum_view::marker::Marker;
use crate::theme::{NEUTRAL, SELECTED};
use glow::HasContext;

/// Channels that can be marked at once.
pub const MAX_MARKERS: usize = 8;

/// Which part of the markers a draw is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// The passbands as tinted bands on the plot: under the trace, so
    /// that the curve keeps its colour where it runs through one.
    Bands,
    /// The channel frequency as a line down the whole display and the
    /// edges of the passband as fainter lines on the plot: over
    /// everything else.
    Lines,
}

/// Channel markers: where each channel is tuned and what it lets through.
/// The selected channel is never hidden by another.
const FRAGMENT_SHADER: &str = r#"
uniform vec2 u_size;
uniform vec2 u_view;
uniform float u_plot;
uniform float u_scale;        // device pixels to a pixel of the layers above
uniform int u_part;           // 0: the passbands, 1: the lines
uniform int u_count;
uniform vec4 u_markers[8];    // passband low and high edge, channel frequency, 1 if selected
uniform vec3 u_selected;      // colour of the selected channel
uniform vec3 u_other;         // and of the others

out vec4 frag;

void main() {
    float hz_per_pixel = (u_view.y - u_view.x) / u_size.x;
    float freq = u_view.x + gl_FragCoord.x * hz_per_pixel;
    // Half the width of a line, in Hz.
    float reach = hz_per_pixel * 0.5 * u_scale;
    bool on_plot = u_size.y - gl_FragCoord.y < u_plot;
    vec4 color = vec4(0.0);
    // What is drawn for the selected channel stays.
    bool settled = false;
    for (int i = 0; i < u_count; i++) {
        vec4 marker = u_markers[i];
        bool selected = marker.w > 0.5;
        if (settled && !selected) continue;
        vec3 tint = selected ? u_selected : u_other;
        float alpha = 0.0;
        if (u_part == 0) {
            if (on_plot && freq >= marker.x && freq < marker.y) alpha = selected ? 0.20 : 0.12;
        } else if (abs(freq - marker.z) < reach) {
            alpha = 0.9;
        } else if (on_plot && (abs(freq - marker.x) < reach || abs(freq - marker.y) < reach)) {
            alpha = selected ? 0.55 : 0.30;
        }
        if (alpha > 0.0 && (selected || alpha > color.a)) {
            color = vec4(tint, alpha);
            settled = selected;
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
    part: Uniform,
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
            // The colours never change: said once.
            gl.use_program(Some(program));
            for (name, color) in [("u_selected", SELECTED), ("u_other", NEUTRAL)] {
                gl.uniform_3_f32_slice(
                    gl.get_uniform_location(program, name).as_ref(),
                    &color.array(),
                );
            }
            Ok(Markers {
                program,
                common: Common::of(gl, program),
                part: gl.get_uniform_location(program, "u_part"),
                count: gl.get_uniform_location(program, "u_count"),
                markers: gl.get_uniform_location(program, "u_markers"),
            })
        }
    }

    /// Draws one part of the first `MAX_MARKERS` of `markers`.
    ///
    /// # Safety
    /// The GL context must be current.
    pub unsafe fn draw(&self, gl: &glow::Context, frame: &Frame, markers: &[Marker], part: Part) {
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
            gl.uniform_1_i32(self.part.as_ref(), part as i32);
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
