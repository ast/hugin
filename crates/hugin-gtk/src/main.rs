//! The Hugin GTK4 client: spectrum and waterfall of the engine's receiver.

mod colormap;
mod net;
mod renderer;
mod view;

use clap::Parser;
use gtk::prelude::*;
use gtk::{cairo, gdk, gio, glib};
use hugin_proto::{
    ClientMsg, DeviceState, Endpoint, ServerMsg, SpectrumSource, StateChange, StreamSpec, Traces,
};
use net::UiEvent;
use renderer::Renderer;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use tokio::sync::mpsc;
use view::View;

#[derive(Debug, Parser)]
#[command(version, about = "Hugin SDR client")]
struct Args {
    /// Engine to connect to: unix:PATH or tcp:HOST:PORT. Defaults to the
    /// per-user Unix socket.
    #[arg(long, short, value_name = "ENDPOINT")]
    connect: Option<Endpoint>,

    /// Frequency to centre the display on at start, in Hz. Defaults to the
    /// receiver's centre frequency.
    #[arg(long, value_name = "HZ")]
    center: Option<f64>,

    /// Width of the display at start, in Hz. Defaults to the receiver's
    /// whole bandwidth.
    #[arg(long, value_name = "HZ")]
    span: Option<f64>,
}

/// Subscription id of the main spectrum display.
const SPECTRUM_SUB: u32 = 1;

/// Share of the display height used by the spectrum plot; the rest is
/// waterfall.
const PLOT_FRACTION: f64 = 0.3;

/// Levels shown as the weakest and strongest colour, in dBFS.
const DB_RANGE: (f32, f32) = (-150.0, -20.0);

const MAX_FPS: u8 = 25;

struct Ui {
    to_engine: mpsc::UnboundedSender<ClientMsg>,
    area: gtk::GLArea,
    scales: gtk::DrawingArea,
    status: gtk::Label,
    renderer: RefCell<Option<Renderer>>,
    view: Cell<Option<View>>,
    device: RefCell<Option<DeviceState>>,
    subscribed: Cell<bool>,
    /// Pointer position over the display, in widget coordinates.
    pointer: Cell<Option<(f64, f64)>>,
    /// The view when the current drag began.
    drag_from: Cell<Option<View>>,
    /// Shown in the status bar instead of the device, when not empty.
    notice: RefCell<String>,
    /// Centre and span asked for on the command line.
    initial: (Option<f64>, Option<f64>),
}

impl Ui {
    /// Widest span the view may be zoomed out to.
    fn max_span(&self) -> f64 {
        self.device
            .borrow()
            .as_ref()
            .map_or(10e6, |device| device.sample_rate * 2.0)
    }

    fn set_view(&self, view: View) {
        self.view.set(Some(view));
        self.subscribe();
        self.area.queue_render();
        self.scales.queue_draw();
    }

    /// Asks the engine for the spectrum of the current view, one bin per
    /// device pixel.
    fn subscribe(&self) {
        let Some(view) = self.view.get() else { return };
        let pixels = self.area.width() * self.area.scale_factor();
        if pixels <= 0 {
            return;
        }
        let spec = StreamSpec::Spectrum {
            source: SpectrumSource::Wideband,
            f_lo: view.f_lo(),
            f_hi: view.f_hi(),
            bins: pixels.clamp(16, renderer::TEX_WIDTH as i32) as u16,
            max_fps: MAX_FPS,
            traces: Traces::MAX,
        };
        let msg = if self.subscribed.replace(true) {
            ClientMsg::UpdateSub {
                sub: SPECTRUM_SUB,
                spec,
            }
        } else {
            ClientMsg::Subscribe {
                sub: SPECTRUM_SUB,
                spec,
            }
        };
        let _ = self.to_engine.send(msg);
    }

    fn set_device(&self, device: Option<DeviceState>) {
        if self.view.get().is_none()
            && let Some(device) = &device
        {
            let center = self.initial.0.unwrap_or(device.center_hz);
            let span = self.initial.1.unwrap_or(device.sample_rate);
            let mut view = View::new(center, device.sample_rate);
            view.zoom(0.5, span / device.sample_rate, device.sample_rate * 2.0);
            self.view.set(Some(view));
        }
        *self.device.borrow_mut() = device;
        self.subscribe();
        self.update_status();
        self.scales.queue_draw();
    }

    fn update_status(&self) {
        let notice = self.notice.borrow();
        let text = if !notice.is_empty() {
            notice.clone()
        } else {
            match self.device.borrow().as_ref() {
                None => {
                    "No receiver is open. Start one with: hugin-ctl open sim && hugin-ctl start"
                        .to_string()
                }
                Some(device) => format!(
                    "{}  ·  centre {}  ·  {} kS/s  ·  {}",
                    device.label,
                    format_hz(device.center_hz, 1000.0),
                    device.sample_rate / 1e3,
                    if device.streaming {
                        "streaming"
                    } else {
                        "stopped"
                    },
                ),
            }
        };
        self.status.set_text(&text);
    }

    fn on_event(&self, event: UiEvent) {
        match event {
            UiEvent::Connected(welcome) => self.set_device(welcome.snapshot.device),
            UiEvent::Msg(ServerMsg::State {
                change: StateChange::Device(device),
                ..
            }) => self.set_device(device),
            UiEvent::Msg(ServerMsg::SubResult {
                result: Err(reason),
                ..
            }) => {
                *self.notice.borrow_mut() =
                    format!("The engine refused the spectrum request: {reason}");
                self.update_status();
            }
            UiEvent::Msg(_) => {}
            UiEvent::Spectrum(header, frame) => {
                if header.sub != SPECTRUM_SUB {
                    return;
                }
                self.area.make_current();
                if self.area.error().is_none()
                    && let Some(renderer) = self.renderer.borrow_mut().as_mut()
                {
                    renderer.push_row(&frame);
                    self.area.queue_render();
                }
            }
            UiEvent::Disconnected(reason) => {
                *self.notice.borrow_mut() = format!("Not connected to the engine: {reason}");
                self.update_status();
            }
        }
    }

    fn on_realize(&self) {
        self.area.make_current();
        if let Some(error) = self.area.error() {
            *self.notice.borrow_mut() = format!("OpenGL is not available: {error}");
            self.update_status();
            return;
        }
        match load_gl().and_then(Renderer::new) {
            Ok(renderer) => *self.renderer.borrow_mut() = Some(renderer),
            Err(reason) => {
                *self.notice.borrow_mut() = format!("Could not set up OpenGL drawing: {reason}");
                self.update_status();
            }
        }
    }

    fn on_render(&self) {
        let scale = self.area.scale_factor();
        let (width, height) = (self.area.width() * scale, self.area.height() * scale);
        if let Some(renderer) = self.renderer.borrow_mut().as_mut() {
            let view = self.view.get().unwrap_or(View::new(0.0, 1.0));
            let plot_height = (height as f64 * PLOT_FRACTION) as f32;
            renderer.draw(view, width, height, plot_height, DB_RANGE);
        }
    }

    /// Draws the frequency and level scales and the pointer read-out over
    /// the GL display.
    fn draw_scales(&self, cr: &cairo::Context, width: f64, height: f64) {
        let Some(view) = self.view.get() else { return };
        let plot_height = (height * PLOT_FRACTION).floor();
        cr.set_font_size(11.0);
        cr.set_line_width(1.0);

        // Frequency grid: a round step that gives about eight divisions.
        let step = nice_step(view.span_hz / 8.0);
        let mut freq = (view.f_lo() / step).ceil() * step;
        while freq < view.f_hi() {
            let x = ((freq - view.f_lo()) / view.span_hz * width).round() + 0.5;
            cr.set_source_rgba(1.0, 1.0, 1.0, 0.10);
            cr.move_to(x, 0.0);
            cr.line_to(x, plot_height);
            let _ = cr.stroke();
            // At the top, clear of the noise floor at the bottom of the plot.
            cr.set_source_rgba(1.0, 1.0, 1.0, 0.75);
            cr.move_to(x + 4.0, 12.0);
            let _ = cr.show_text(&format_hz(freq, step));
            freq += step;
        }

        // Level grid every 20 dB.
        let (db_min, db_max) = (DB_RANGE.0 as f64, DB_RANGE.1 as f64);
        let mut db = (db_max / 20.0).floor() * 20.0;
        while db > db_min {
            let y = ((db_max - db) / (db_max - db_min) * plot_height).round() + 0.5;
            cr.set_source_rgba(1.0, 1.0, 1.0, 0.10);
            cr.move_to(0.0, y);
            cr.line_to(width, y);
            let _ = cr.stroke();
            // Below the frequency labels.
            if y > 30.0 {
                cr.set_source_rgba(1.0, 1.0, 1.0, 0.55);
                cr.move_to(4.0, y - 3.0);
                let _ = cr.show_text(&format!("{db:.0} dBFS"));
            }
            db -= 20.0;
        }

        // Edge between plot and waterfall.
        cr.set_source_rgba(1.0, 1.0, 1.0, 0.25);
        cr.move_to(0.0, plot_height + 0.5);
        cr.line_to(width, plot_height + 0.5);
        let _ = cr.stroke();

        if let Some((x, _)) = self.pointer.get() {
            cr.set_source_rgba(1.0, 0.85, 0.3, 0.6);
            cr.move_to(x.round() + 0.5, 0.0);
            cr.line_to(x.round() + 0.5, height);
            let _ = cr.stroke();

            let label = format_hz(view.freq_at(x / width), view.span_hz / width);
            let label_x = if x > width - 130.0 {
                x - 125.0
            } else {
                x + 6.0
            };
            cr.set_source_rgba(1.0, 0.9, 0.5, 1.0);
            cr.move_to(label_x, 27.0);
            let _ = cr.show_text(&label);
        }
    }
}

/// The smallest of 1, 2 or 5 times a power of ten that is at least `raw`.
fn nice_step(raw: f64) -> f64 {
    let magnitude = 10f64.powf(raw.max(1e-9).log10().floor());
    [1.0, 2.0, 5.0, 10.0]
        .into_iter()
        .map(|factor| factor * magnitude)
        .find(|&step| step >= raw)
        .unwrap_or(10.0 * magnitude)
}

/// A frequency in MHz with as many decimals as `resolution_hz` calls for.
fn format_hz(freq_hz: f64, resolution_hz: f64) -> String {
    let decimals = (6.0 - resolution_hz.max(1.0).log10().floor()).clamp(0.0, 6.0) as usize;
    format!("{:.*} MHz", decimals, freq_hz / 1e6)
}

/// Makes the current GL context usable through `glow`.
fn load_gl() -> Result<glow::Context, String> {
    type GetProcAddress = unsafe extern "C" fn(*const std::ffi::c_char) -> *const std::ffi::c_void;

    // GTK creates its GL contexts through EGL, on Wayland and on X11, so the
    // library is already loaded; this only obtains a handle to it.
    // SAFETY: loading a system library whose initialisers have already run.
    let egl = unsafe { libloading::os::unix::Library::new("libEGL.so.1") }
        .map_err(|err| format!("libEGL is missing: {err}"))?;
    // SAFETY: eglGetProcAddress has this signature in every EGL version.
    let get_proc_address: GetProcAddress =
        *unsafe { egl.get::<GetProcAddress>(b"eglGetProcAddress\0") }
            .map_err(|err| format!("libEGL has no eglGetProcAddress: {err}"))?;
    // The function addresses must stay valid for the whole run.
    std::mem::forget(egl);

    // SAFETY: a valid NUL-terminated name.
    if unsafe { get_proc_address(c"glGetString".as_ptr()) }.is_null() {
        return Err("the GL context was not created through EGL".into());
    }
    // SAFETY: the caller has made a GL context current, and the loader
    // returns addresses of functions of that context's API.
    Ok(unsafe { glow::Context::from_loader_function_cstr(|name| get_proc_address(name.as_ptr())) })
}

/// An instrument display is dark whatever the desktop theme is.
fn prefer_dark() {
    let Some(settings) = gtk::Settings::default() else {
        return;
    };
    // GTK 4.20 replaced the boolean setting with a colour-scheme one and
    // warns about the old name; use whichever this GTK has.
    const SCHEME: &str = "gtk-interface-color-scheme";
    let scheme = settings.find_property(SCHEME).and_then(|property| {
        glib::EnumClass::with_type(property.value_type())?.to_value_by_nick("dark")
    });
    match scheme {
        Some(dark) => settings.set_property_from_value(SCHEME, &dark),
        None => settings.set_gtk_application_prefer_dark_theme(true),
    }
}

fn build(app: &gtk::Application, endpoint: Endpoint, initial: (Option<f64>, Option<f64>)) {
    prefer_dark();

    let area = gtk::GLArea::new();
    area.set_allowed_apis(gdk::GLAPI::GL | gdk::GLAPI::GLES);
    area.set_hexpand(true);
    area.set_vexpand(true);

    let scales = gtk::DrawingArea::new();
    scales.set_can_target(false);

    let display = gtk::Overlay::new();
    display.set_child(Some(&area));
    display.add_overlay(&scales);

    let status = gtk::Label::new(Some("Connecting to the engine…"));
    status.set_xalign(0.0);
    status.set_margin_start(8);
    status.set_margin_end(8);
    status.set_margin_top(4);
    status.set_margin_bottom(4);
    status.set_ellipsize(gtk::pango::EllipsizeMode::End);

    let layout = gtk::Box::new(gtk::Orientation::Vertical, 0);
    layout.append(&display);
    layout.append(&status);

    let (to_engine, ui_events) = net::spawn(endpoint);
    let ui = Rc::new(Ui {
        to_engine,
        area: area.clone(),
        scales: scales.clone(),
        status,
        renderer: RefCell::new(None),
        view: Cell::new(None),
        device: RefCell::new(None),
        subscribed: Cell::new(false),
        pointer: Cell::new(None),
        drag_from: Cell::new(None),
        notice: RefCell::new(String::new()),
        initial,
    });

    area.connect_realize(glib::clone!(
        #[strong]
        ui,
        move |_| ui.on_realize()
    ));
    area.connect_unrealize(glib::clone!(
        #[strong]
        ui,
        move |area| {
            area.make_current();
            if let Some(renderer) = ui.renderer.borrow_mut().take() {
                renderer.destroy();
            }
        }
    ));
    area.connect_render(glib::clone!(
        #[strong]
        ui,
        move |_, _| {
            ui.on_render();
            glib::Propagation::Stop
        }
    ));
    area.connect_resize(glib::clone!(
        #[strong]
        ui,
        move |_, _, _| ui.subscribe()
    ));
    scales.set_draw_func(glib::clone!(
        #[strong]
        ui,
        move |_, cr, width, height| ui.draw_scales(cr, width as f64, height as f64)
    ));

    // Scroll to zoom around the pointer.
    let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
    scroll.connect_scroll(glib::clone!(
        #[strong]
        ui,
        move |_, _, dy| {
            if let Some(mut view) = ui.view.get() {
                let width = ui.area.width().max(1) as f64;
                let x = ui.pointer.get().map_or(0.5, |(x, _)| x / width);
                view.zoom(x, 1.25f64.powf(dy), ui.max_span());
                ui.set_view(view);
            }
            glib::Propagation::Stop
        }
    ));
    display.add_controller(scroll);

    // Drag to pan.
    let drag = gtk::GestureDrag::new();
    drag.connect_drag_begin(glib::clone!(
        #[strong]
        ui,
        move |_, _, _| ui.drag_from.set(ui.view.get())
    ));
    drag.connect_drag_update(glib::clone!(
        #[strong]
        ui,
        move |_, dx, _| {
            if let Some(mut view) = ui.drag_from.get() {
                view.pan(dx / ui.area.width().max(1) as f64);
                ui.set_view(view);
            }
        }
    ));
    display.add_controller(drag);

    let motion = gtk::EventControllerMotion::new();
    motion.connect_motion(glib::clone!(
        #[strong]
        ui,
        move |_, x, y| {
            ui.pointer.set(Some((x, y)));
            ui.scales.queue_draw();
        }
    ));
    motion.connect_leave(glib::clone!(
        #[strong]
        ui,
        move |_| {
            ui.pointer.set(None);
            ui.scales.queue_draw();
        }
    ));
    display.add_controller(motion);

    glib::spawn_future_local(glib::clone!(
        #[strong]
        ui,
        async move {
            while let Ok(event) = ui_events.recv().await {
                ui.on_event(event);
            }
        }
    ));

    let window = gtk::ApplicationWindow::builder()
        .application(app)
        .title("Hugin")
        .default_width(1200)
        .default_height(700)
        .child(&layout)
        .build();
    window.present();
}

fn main() -> glib::ExitCode {
    let args = Args::parse();
    let endpoint = args.connect.unwrap_or_else(Endpoint::default_unix);

    let app = gtk::Application::builder()
        .application_id("se.hugin.Gtk")
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    let initial = (args.center, args.span.filter(|span| *span > 0.0));
    app.connect_activate(move |app| build(app, endpoint.clone(), initial));
    // The command line has been handled above; GTK gets none of it.
    app.run_with_args::<&str>(&[])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nice_steps() {
        assert_eq!(nice_step(96_000.0), 100_000.0);
        assert_eq!(nice_step(12_000.0), 20_000.0);
        assert_eq!(nice_step(30.0), 50.0);
        assert_eq!(nice_step(100.0), 100.0);
    }

    #[test]
    fn frequency_labels() {
        assert_eq!(format_hz(7_100_000.0, 100_000.0), "7.1 MHz");
        assert_eq!(format_hz(7_123_456.0, 1000.0), "7.123 MHz");
        assert_eq!(format_hz(7_123_456.0, 1.0), "7.123456 MHz");
        assert_eq!(format_hz(14_000_000.0, 5e6), "14 MHz");
    }
}
