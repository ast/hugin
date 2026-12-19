//! OpenGL drawing of the display: everything that changes with every row
//! received is drawn here, by the GPU.
//!
//! The display is drawn in passes, one after the other, each a type of
//! its own with its shader and whatever it keeps:
//!
//! - [`Waterfall`]: the history of rows, and the plot's background;
//! - [`Markers`]: the channels, in two parts: their passbands under the
//!   trace and their lines over it;
//! - [`Trace`]: the newest row as a curve over the plot.
//!
//! The rows themselves are in [`History`]: a ring of texture rows, each
//! with the frequency range it covers. The waterfall looks every pixel up
//! by frequency in its row's own range, so panning and zooming redraw the
//! whole history at once: old rows land in the right place, coarser than
//! new ones after zooming in, and blank where they have no data.
//!
//! Per row received, the CPU uploads that one row (a few kilobytes) and
//! works out the trace's decay. Per frame it only sets a handful of
//! shader settings; nothing uses a vertex buffer, and no name is looked
//! up while drawing.
//!
//! What is drawn over this — scales, band plan, pointer — is not here:
//! those are GTK render nodes, recorded only when they change (see
//! `scales`, `band_overlay` and `pointer_overlay`).

mod frame;
mod history;
mod markers;
mod program;
mod trace;
mod waterfall;

pub use history::TEX_WIDTH;
pub use markers::MAX_MARKERS;

use super::marker::Marker;
use super::view::View;
use crate::display_settings::DisplaySettings;
use crate::palette::Palette;
use frame::Frame;
use glow::HasContext;
use history::{History, RowMeta};
use hugin_proto::SpectrumFrame;
use markers::{Markers, Part};
use trace::Trace;
use waterfall::Waterfall;

pub struct Renderer {
    gl: glow::Context,
    /// Nothing is read from it, but core OpenGL draws nothing without one.
    vertex_array: glow::VertexArray,
    history: History,
    waterfall: Waterfall,
    trace: Trace,
    markers: Markers,
}

impl Renderer {
    /// Must be called with the GL context current.
    pub fn new(gl: glow::Context) -> Result<Renderer, String> {
        // SAFETY: plain GL calls on the current context; every object
        // created here is owned by the returned renderer.
        unsafe {
            let vertex_array = gl.create_vertex_array()?;
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            let history = History::new(&gl)?;
            let waterfall = Waterfall::new(&gl)?;
            let trace = Trace::new(&gl)?;
            let markers = Markers::new(&gl)?;
            gl.use_program(None);
            Ok(Renderer {
                gl,
                vertex_array,
                history,
                waterfall,
                trace,
                markers,
            })
        }
    }

    /// Sets how fast the trace falls after a signal disappears, in dB per
    /// second; `None` shows every row as it is.
    pub fn set_decay(&mut self, db_per_s: Option<f32>) {
        self.trace.set_decay(db_per_s);
    }

    /// Colours the waterfall in `palette`. Must be called with the GL
    /// context current.
    pub fn set_palette(&mut self, palette: Palette) {
        // SAFETY: the context is current, as the caller promises.
        unsafe { self.waterfall.set_palette(&self.gl, palette) };
    }

    /// Keeps the strongest level each frequency has had as a second
    /// curve, or stops doing so.
    pub fn set_peak_hold(&mut self, hold: bool) {
        self.trace.set_peak_hold(hold);
    }

    /// Forgets the strongest levels kept.
    pub fn clear_peak(&mut self) {
        self.trace.clear_peak();
    }

    /// Stores a new row at the top of the waterfall and advances the trace.
    /// Must be called with the GL context current.
    pub fn push_row(&mut self, frame: &SpectrumFrame) {
        let bins = (frame.bins as usize).min(TEX_WIDTH);
        if bins == 0 || !frame.traces.max {
            return;
        }
        let meta = RowMeta {
            f_lo: frame.f_lo,
            f_hi: frame.f_hi,
            bins: bins as u16,
            valid: true,
        };
        let levels = &frame.trace(0)[..bins];
        // SAFETY: the context is current, as the caller promises, and
        // `levels` is no longer than the textures are wide.
        unsafe {
            self.history.push(&self.gl, meta, levels);
            self.trace.push(&self.gl, meta, levels, frame.dur_us);
        }
    }

    /// Draws into a viewport of this width and height in pixels, `scale`
    /// of them to a pixel of the layers above, with the top
    /// `plot_height` pixels showing the newest row as a trace and the
    /// waterfall below, each between the levels `display` gives it. Must
    /// be called with the GL context current.
    pub fn draw(
        &mut self,
        view: View,
        (width, height): (i32, i32),
        plot_height: f32,
        scale: f32,
        display: &DisplaySettings,
        markers: &[Marker],
    ) {
        let gl = &self.gl;
        // SAFETY: plain GL calls on objects owned by this renderer.
        unsafe {
            self.history.follow(gl, view);
            let frame = Frame {
                width,
                height,
                plot_height,
                scale,
                view,
                origin_hz: self.history.origin_hz,
            };
            gl.viewport(0, 0, width, height);
            gl.bind_vertex_array(Some(self.vertex_array));

            self.waterfall
                .draw(gl, &frame, &self.history, display.waterfall_db());
            self.markers.draw(gl, &frame, markers, Part::Bands);
            self.trace.draw(gl, &frame, display.spectrum_db());
            self.markers.draw(gl, &frame, markers, Part::Lines);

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
            self.waterfall.destroy(&self.gl);
            self.trace.destroy(&self.gl);
            self.markers.destroy(&self.gl);
            self.history.destroy(&self.gl);
            self.gl.delete_vertex_array(self.vertex_array);
        }
    }
}
