//! The Hugin GTK4 client: spectrum and waterfall of the engine's receiver,
//! with one receive channel to listen on.

mod colormap;
mod decay;
mod frequency_display;
mod net;
mod param_group;
mod renderer;
mod scales;
mod side_panel;
mod view;

use clap::{Parser, ValueEnum};
use frequency_display::FrequencyDisplay;
use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use hugin_client::{AudioOutput, AudioSink};
use hugin_proto::{
    AudioCodec, ChannelConfig, ChannelState, ChannelStatus, ClientMsg, Command, DemodDesc,
    Endpoint, EngineState, ServerMsg, SpectrumConfig, SpectrumFrame, SpectrumSource, StateChange,
    StreamSpec, Traces,
};
use hugin_types::ChannelId;
use net::{AUDIO_SUB, Playback, SPECTRUM_SUB, UiEvent};
use renderer::{Marker, Renderer};
use scales::{ScaleOverlay, Scales};
use side_panel::{PanelAction, SidePanel};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use tokio::sync::mpsc;
use view::View;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Codec {
    /// Uncompressed; for an engine on the same machine or network.
    Pcm,
    /// Compressed to 32 kbit/s; for an engine reached over the internet.
    Opus,
}

#[derive(Debug, Clone, Parser)]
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

    /// Frequency to tune the channel to at start, in Hz.
    #[arg(long, value_name = "HZ")]
    tune: Option<f64>,

    /// Demodulator to select at start: am, usb, lsb or cw.
    #[arg(long, value_name = "MODE")]
    mode: Option<String>,

    /// Volume at start, from 0 to 1.
    #[arg(long, default_value_t = 0.5)]
    volume: f64,

    /// Do not open the sound card.
    #[arg(long)]
    no_audio: bool,

    /// Audio coding. Defaults to pcm over a Unix socket and opus over TCP.
    #[arg(long, value_enum)]
    codec: Option<Codec>,
}

/// Share of the display height used by the spectrum plot; the rest is
/// waterfall.
const PLOT_FRACTION: f64 = 0.3;

/// Levels shown as the weakest and strongest colour before any spectrum
/// has arrived, in dBFS.
const INITIAL_DB_RANGE: (f32, f32) = (-150.0, -20.0);

/// How far the display range moves towards the levels of each new row.
const RANGE_TRACKING: f32 = 0.05;

const MAX_FPS: u8 = 25;

const OPUS_BITRATE: u32 = 32_000;

/// Tuning step of Shift+scroll, in Hz.
const FINE_TUNE_HZ: f64 = 10.0;

/// Tuning step of Ctrl+scroll, in Hz.
const COARSE_TUNE_HZ: f64 = 1000.0;

/// A press that moves less than this many pixels is a click, not a drag.
const CLICK_SLOP: f64 = 4.0;

struct Ui {
    args: Args,
    to_engine: mpsc::UnboundedSender<ClientMsg>,
    area: gtk::GLArea,
    scales: ScaleOverlay,
    status: gtk::Label,
    /// The frequency being listened to.
    tuned: FrequencyDisplay,
    /// The frequency the receiver hardware is centred on.
    center: FrequencyDisplay,
    /// The centre frequency the display was last arranged around.
    shown_center: Cell<Option<f64>>,
    /// Settings beside the display.
    panel: Rc<SidePanel>,
    /// Display levels fixed by the user, instead of following the band.
    fixed_levels: Cell<Option<(f32, f32)>>,
    mode: gtk::DropDown,
    mode_names: gtk::StringList,
    /// Keeps the sound card open.
    _audio: Option<AudioOutput>,
    sink: Option<AudioSink>,
    codec: AudioCodec,
    renderer: RefCell<Option<Renderer>>,
    view: Cell<Option<View>>,
    /// Levels shown as the weakest and strongest colour, in dBFS. Follows
    /// the band's noise floor and its strongest signals.
    db_range: Cell<(f32, f32)>,
    /// Mirror of the engine's state.
    state: RefCell<EngineState>,
    demods: RefCell<Vec<DemodDesc>>,
    /// The channel this window tunes and listens to.
    selected: Cell<Option<ChannelId>>,
    /// A channel has been asked for and not yet announced.
    creating: Cell<bool>,
    /// A selector is being set from engine state, not by the user.
    syncing_mode: Cell<bool>,
    spectrum_subscribed: Cell<bool>,
    next_req: Cell<u32>,
    /// Pointer position over the display, in widget coordinates.
    pointer: Cell<Option<(f64, f64)>>,
    /// The view and pointer position when the current press began.
    press: Cell<Option<(View, f64)>>,
    /// Scrolling not yet turned into tuning steps; touchpads scroll in
    /// fractions of a notch.
    tune_scroll: Cell<f64>,
    /// A problem that stops the display from working; shown in the status
    /// bar until the program is restarted.
    fault: RefCell<String>,
    /// The engine's refusal of the last command, until one succeeds.
    refusal: RefCell<String>,
}

impl Ui {
    fn send(&self, cmd: Command) {
        let req = self.next_req.get();
        self.next_req.set(req.wrapping_add(1));
        let _ = self.to_engine.send(ClientMsg::Cmd { req, cmd });
    }

    /// Widest span the view may be zoomed out to.
    fn max_span(&self) -> f64 {
        self.state
            .borrow()
            .device
            .as_ref()
            .map_or(10e6, |device| device.sample_rate * 2.0)
    }

    fn channel(&self) -> Option<ChannelState> {
        let selected = self.selected.get()?;
        self.state
            .borrow()
            .channels
            .iter()
            .find(|channel| channel.id == selected)
            .cloned()
    }

    fn set_view(&self, view: View) {
        self.view.set(Some(view));
        self.subscribe_spectrum();
        self.area.queue_render();
        self.update_scales();
    }

    /// Asks the engine for the spectrum of the current view, one bin per
    /// device pixel.
    fn subscribe_spectrum(&self) {
        let Some(view) = self.view.get() else { return };
        let pixels = self.area.width() * self.area.scale_factor();
        if pixels <= 0 {
            return;
        }
        // One bin per pixel, but never more bins than the engine's FFT has
        // across the view: when zoomed in that far the trace is drawn
        // through the real data points, not through copies of them.
        let resolved = {
            let state = self.state.borrow();
            state.device.as_ref().map_or(f64::MAX, |device| {
                view.span_hz / (device.sample_rate / state.spectrum.fft_size as f64)
            })
        };
        let bins = (pixels as f64)
            .min(resolved.ceil())
            .clamp(16.0, renderer::TEX_WIDTH as f64);
        let spec = StreamSpec::Spectrum {
            source: SpectrumSource::Wideband,
            f_lo: view.f_lo(),
            f_hi: view.f_hi(),
            bins: bins as u16,
            max_fps: MAX_FPS,
            // The peak of everything in each column, so that a narrow
            // signal is never lost between pixels.
            traces: Traces::MAX,
        };
        let msg = if self.spectrum_subscribed.replace(true) {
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

    /// The first view: the receiver's whole band, or what the command line
    /// asked for.
    fn init_view(&self) {
        if self.view.get().is_some() {
            return;
        }
        let Some((center, rate)) = self
            .state
            .borrow()
            .device
            .as_ref()
            .map(|device| (device.center_hz, device.sample_rate))
        else {
            return;
        };
        let mut view = View::new(self.args.center.unwrap_or(center), rate);
        if let Some(span) = self.args.span.filter(|span| *span > 0.0) {
            view.zoom(0.5, span / rate, rate * 2.0);
        }
        self.view.set(Some(view));
        self.subscribe_spectrum();
    }

    /// Keeps the display on the receiver's band when the receiver is
    /// retuned, by this window or by anyone else.
    fn follow_retune(&self) {
        let Some(center) = self
            .state
            .borrow()
            .device
            .as_ref()
            .map(|device| device.center_hz)
        else {
            return;
        };
        let previous = self.shown_center.replace(Some(center));
        if previous == Some(center) {
            return;
        }
        // Move the view by as much as the band moved, keeping the zoom.
        if let (Some(previous), Some(mut view)) = (previous, self.view.get()) {
            view.center_hz += center - previous;
            self.set_view(view);
        }
    }

    /// Tunes to a frequency the user asked for, wherever it is. If the
    /// receiver's band does not reach it, the receiver is moved so that it
    /// does, keeping the channel where it sat within the band if possible.
    /// The centre display shows that this happened.
    fn tune_anywhere(&self, freq_hz: f64) {
        let band = self
            .state
            .borrow()
            .device
            .as_ref()
            .map(|device| (device.center_hz, device.sample_rate));
        if let Some((center, rate)) = band
            && (freq_hz - center).abs() > 0.45 * rate
        {
            let offset = self
                .channel()
                .map_or(0.0, |channel| channel.freq_hz - center)
                .clamp(-0.25 * rate, 0.25 * rate);
            self.send(Command::SetCenter(freq_hz - offset));
        }
        self.tune(freq_hz);
    }

    /// The demodulator chosen in the mode selector.
    fn chosen_demod(&self) -> Option<String> {
        self.demods
            .borrow()
            .get(self.mode.selected() as usize)
            .map(|demod| demod.id.clone())
    }

    /// Moves the channel to `freq_hz`, creating it on first use.
    fn tune(&self, freq_hz: f64) {
        match self.selected.get() {
            Some(id) => {
                // Move the marker at once; the engine's answer confirms it.
                if let Some(channel) = self
                    .state
                    .borrow_mut()
                    .channels
                    .iter_mut()
                    .find(|channel| channel.id == id)
                {
                    channel.freq_hz = freq_hz;
                }
                self.send(Command::SetChannelFreq(id, freq_hz));
                self.refresh();
            }
            None => {
                let Some(demod) = self.chosen_demod() else {
                    return;
                };
                if !self.creating.replace(true) {
                    self.send(Command::CreateChannel(ChannelConfig { freq_hz, demod }));
                }
            }
        }
    }

    /// Makes `id` the channel this window tunes and listens to.
    fn select(&self, id: ChannelId) {
        self.selected.set(Some(id));
        self.creating.set(false);
        if self.sink.is_some() {
            let spec = StreamSpec::Audio {
                channel: id,
                codec: self.codec,
            };
            let _ = self.to_engine.send(ClientMsg::Subscribe {
                sub: AUDIO_SUB,
                spec,
            });
        }
    }

    /// Brings the selection in line with the channels that exist.
    fn reconcile_selection(&self) {
        let (exists, first) = {
            let state = self.state.borrow();
            let exists = self
                .selected
                .get()
                .is_some_and(|id| state.channels.iter().any(|c| c.id == id));
            (exists, state.channels.first().map(|channel| channel.id))
        };
        if exists {
            return;
        }
        if self.selected.take().is_some() {
            let _ = self
                .to_engine
                .send(ClientMsg::Unsubscribe { sub: AUDIO_SUB });
        }
        if let Some(id) = first {
            self.select(id);
        }
    }

    /// Redraws everything that shows engine state.
    fn refresh(&self) {
        let channel = self.channel();

        // The mode selector follows the channel, without that counting as
        // the user choosing a mode.
        if let Some(channel) = &channel
            && let Some(index) = self
                .demods
                .borrow()
                .iter()
                .position(|demod| demod.id == channel.demod)
            && self.mode.selected() != index as u32
        {
            self.syncing_mode.set(true);
            self.mode.set_selected(index as u32);
            self.syncing_mode.set(false);
        }

        self.panel
            .sync(&self.state.borrow(), channel.as_ref(), self.db_range.get());
        // Channel markers are part of the GL picture.
        self.area.queue_render();

        // Without a channel the tuned display shows, dimmed, where one
        // would start: the receiver's centre.
        let device_center = self
            .state
            .borrow()
            .device
            .as_ref()
            .map(|device| device.center_hz);
        match &channel {
            Some(channel) => self.tuned.show(
                channel.freq_hz,
                false,
                channel.status == ChannelStatus::OutOfBand,
            ),
            None => self.tuned.show(device_center.unwrap_or(0.0), true, false),
        }
        self.center
            .show(device_center.unwrap_or(0.0), device_center.is_none(), false);

        let fault = self.fault.borrow();
        let refusal = self.refusal.borrow();
        let state = self.state.borrow();
        let text = if !fault.is_empty() {
            fault.clone()
        } else if !refusal.is_empty() {
            format!("The engine refused: {refusal}")
        } else {
            match state.device.as_ref() {
                None => {
                    "No receiver is open. Start one with: hugin-ctl open sim && hugin-ctl start"
                        .to_string()
                }
                Some(device) => {
                    let mut text = format!(
                        "{}  ·  centre {}  ·  {} kS/s  ·  {}",
                        device.label,
                        format_hz(device.center_hz, 1000.0),
                        device.sample_rate / 1e3,
                        if device.streaming {
                            "streaming"
                        } else {
                            "stopped"
                        },
                    );
                    if channel
                        .as_ref()
                        .is_some_and(|c| c.status == ChannelStatus::OutOfBand)
                    {
                        text.push_str("  ·  the channel is outside the receiver's band");
                    }
                    if self.sink.is_none() && !self.args.no_audio {
                        text.push_str("  ·  no audio output");
                    }
                    text
                }
            }
        };
        self.status.set_text(&text);
        self.update_scales();
    }

    fn on_event(&self, event: UiEvent) {
        match event {
            UiEvent::Connected(welcome) => {
                *self.state.borrow_mut() = welcome.snapshot;
                for demod in &welcome.demods {
                    self.mode_names.append(&demod.name);
                }
                *self.demods.borrow_mut() = welcome.demods;

                // Mode from the command line, else upper sideband.
                let wanted = self.args.mode.as_deref().unwrap_or("usb");
                let index = self
                    .demods
                    .borrow()
                    .iter()
                    .position(|demod| demod.name.eq_ignore_ascii_case(wanted));
                self.syncing_mode.set(true);
                self.mode.set_selected(index.unwrap_or(0) as u32);
                self.syncing_mode.set(false);

                self.init_view();
                self.follow_retune();
                self.reconcile_selection();
                if let Some(freq) = self.args.tune {
                    if let (Some(id), Some(demod), Some(_)) =
                        (self.selected.get(), self.chosen_demod(), &self.args.mode)
                    {
                        self.send(Command::SetChannelDemod(id, demod));
                    }
                    self.tune(freq);
                }
                self.refresh();
            }
            UiEvent::Msg(ServerMsg::State { change, .. }) => {
                let about_spectrum = matches!(change, StateChange::Spectrum(_));
                let about_channels =
                    !matches!(change, StateChange::Device(_) | StateChange::Spectrum(_));
                change.apply(&mut self.state.borrow_mut());
                if about_channels {
                    self.reconcile_selection();
                }
                self.init_view();
                self.follow_retune();
                // The number of bins worth asking for depends on the FFT.
                if about_spectrum {
                    self.subscribe_spectrum();
                }
                self.refresh();
            }
            UiEvent::Msg(ServerMsg::CmdResult { result, .. }) => {
                if result.is_err() {
                    self.creating.set(false);
                }
                *self.refusal.borrow_mut() = result.err().unwrap_or_default();
                self.refresh();
            }
            UiEvent::Msg(ServerMsg::SubResult {
                result: Err(reason),
                ..
            }) => {
                *self.refusal.borrow_mut() = reason;
                self.refresh();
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
                    if let Some(wanted) = level_range(frame.trace(0)) {
                        let (low, high) = self.db_range.get();
                        let range = self.fixed_levels.get().unwrap_or((
                            low + (wanted.0 - low) * RANGE_TRACKING,
                            high + (wanted.1 - high) * RANGE_TRACKING,
                        ));
                        self.db_range.set(range);
                        self.panel.show_levels(range);
                        self.update_scales();
                    }
                }
            }
            UiEvent::Disconnected(reason) => {
                *self.fault.borrow_mut() = format!("Not connected to the engine: {reason}");
                self.refresh();
            }
        }
    }

    fn on_realize(&self) {
        self.area.make_current();
        if let Some(error) = self.area.error() {
            *self.fault.borrow_mut() = format!("OpenGL is not available: {error}");
            self.refresh();
            return;
        }
        match load_gl().and_then(Renderer::new) {
            Ok(mut renderer) => {
                renderer.set_decay(self.panel.decay());
                *self.renderer.borrow_mut() = Some(renderer);
            }
            Err(reason) => {
                *self.fault.borrow_mut() = format!("Could not set up OpenGL drawing: {reason}");
                self.refresh();
            }
        }
    }

    fn on_render(&self) {
        let scale = self.area.scale_factor();
        let (width, height) = (self.area.width() * scale, self.area.height() * scale);
        if let Some(renderer) = self.renderer.borrow_mut().as_mut() {
            let view = self.view.get().unwrap_or(View::new(0.0, 1.0));
            let plot_height = (height as f64 * PLOT_FRACTION) as f32;
            let markers: Vec<Marker> = self
                .state
                .borrow()
                .channels
                .iter()
                .take(renderer::MAX_MARKERS)
                .map(|channel| Marker {
                    low_hz: channel.freq_hz + channel.passband.0 as f64,
                    high_hz: channel.freq_hz + channel.passband.1 as f64,
                    center_hz: channel.freq_hz,
                    selected: self.selected.get() == Some(channel.id),
                })
                .collect();
            renderer.draw(
                view,
                width,
                height,
                plot_height,
                self.db_range.get(),
                &markers,
            );
        }
    }

    /// Carries out what the user did in the settings panel.
    fn on_panel(&self, action: PanelAction) {
        let spectrum = self.state.borrow().spectrum;
        match action {
            PanelAction::ChannelParam(id, value) => {
                if let Some(channel) = self.selected.get() {
                    self.send(Command::SetChannelParam { channel, id, value });
                }
            }
            PanelAction::DeviceParam(id, value) => self.send(Command::SetDeviceParam { id, value }),
            PanelAction::Run(true) => self.send(Command::StartStream),
            PanelAction::Run(false) => self.send(Command::StopStream),
            PanelAction::SampleRate(hz) => self.send(Command::SetSampleRate(hz)),
            PanelAction::FftSize(fft_size) => self.send(Command::SetSpectrum(SpectrumConfig {
                fft_size,
                ..spectrum
            })),
            PanelAction::Window(window) => {
                self.send(Command::SetSpectrum(SpectrumConfig { window, ..spectrum }))
            }
            PanelAction::RowsPerSecond(rows_per_s) => {
                self.send(Command::SetSpectrum(SpectrumConfig {
                    rows_per_s,
                    ..spectrum
                }))
            }
            PanelAction::Decay(decay) => {
                if let Some(renderer) = self.renderer.borrow_mut().as_mut() {
                    renderer.set_decay(decay);
                }
            }
            PanelAction::Levels(levels) => {
                self.fixed_levels.set(levels);
                if let Some(levels) = levels {
                    self.db_range.set(levels);
                    self.update_scales();
                    self.area.queue_render();
                }
            }
        }
    }

    /// Hands the overlay what it should show. Cheap to call: the overlay
    /// only redraws if something on it changed.
    fn update_scales(&self) {
        let (low, high) = self.db_range.get();
        self.scales.set(Scales {
            view: self.view.get(),
            // Whole decibels: the slow drift of the automatic level range
            // should not redraw the labels on every frame.
            db_range: (low.round() as i32, high.round() as i32),
            plot_fraction: PLOT_FRACTION,
            pointer_x: self.pointer.get().map(|(x, _)| x),
        });
    }

    /// Tunes the channel by scrolling: one step per wheel notch, landing on
    /// multiples of the step.
    fn on_tune_scroll(&self, delta: f64, step_hz: f64) {
        let Some(channel) = self.channel() else {
            return;
        };
        let pending = self.tune_scroll.get() + delta;
        let notches = pending.trunc();
        self.tune_scroll.set(pending - notches);
        if notches != 0.0 {
            // Scrolling up gives negative deltas and raises the frequency.
            self.tune_anywhere(tune_step(channel.freq_hz, -notches as i32, step_hz));
        }
    }

    /// A click on the display tunes the channel there.
    fn on_click(&self, x: f64) {
        let Some(view) = self.view.get() else { return };
        let width = self.area.width().max(1) as f64;
        // Round to the finest step a pixel can point at.
        let step = 10f64
            .powf((view.span_hz / width).log10().floor())
            .clamp(1.0, 1000.0);
        self.tune_anywhere((view.freq_at(x / width) / step).round() * step);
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

/// The display range that suits a row of quantised levels: from a little
/// under the noise floor to a little over the strongest signal, and at
/// least 60 dB wide. `None` if the row holds no data.
fn level_range(levels: &[u8]) -> Option<(f32, f32)> {
    let mut histogram = [0usize; 256];
    for &level in levels {
        histogram[level as usize] += 1;
    }
    let total: usize = histogram[1..].iter().sum();
    if total == 0 {
        return None;
    }
    // The level a fifth of the bins lie below: noise, unless the band is
    // packed with signals.
    let mut below = 0;
    let floor = (1..=255u8).find(|&level| {
        below += histogram[level as usize];
        below * 5 >= total
    })?;
    let peak = (1..=255u8)
        .rev()
        .find(|&level| histogram[level as usize] > 0)?;
    let low = SpectrumFrame::dequantize(floor)? - 10.0;
    let high = (SpectrumFrame::dequantize(peak)? + 10.0).max(low + 60.0);
    Some((low, high))
}

/// The frequency `steps` steps from `freq_hz` on the grid of multiples of
/// `step_hz`. From between two grid points the first step goes to the next
/// grid point in that direction.
fn tune_step(freq_hz: f64, steps: i32, step_hz: f64) -> f64 {
    let position = freq_hz / step_hz;
    let on_grid = (position - position.round()).abs() < 1e-6;
    let start = if on_grid {
        position.round()
    } else if steps > 0 {
        position.floor()
    } else {
        position.ceil()
    };
    (start + steps as f64) * step_hz
}

/// Gain for a volume control position from 0 to 1. Squared, because
/// loudness is not heard linearly; unity gain sits at about 0.7.
fn volume_gain(position: f64) -> f32 {
    let position = position.clamp(0.0, 1.0);
    (2.0 * position * position) as f32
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

fn build(app: &gtk::Application, args: Args) {
    prefer_dark();
    let endpoint = args.connect.clone().unwrap_or_else(Endpoint::default_unix);

    let area = gtk::GLArea::new();
    area.set_allowed_apis(gdk::GLAPI::GL | gdk::GLAPI::GLES);
    area.set_hexpand(true);
    area.set_vexpand(true);

    let scales = ScaleOverlay::new();
    scales.set_can_target(false);

    let display = gtk::Overlay::new();
    display.set_child(Some(&area));
    display.add_overlay(&scales);

    // Controls above the display.
    let tuned = FrequencyDisplay::new(2.3);
    tuned.set_tooltip_text(Some(
        "Tuned frequency. Scroll over a digit or click its upper or lower half to change it; \
         right-click clears the digits below; type a number in MHz and press Enter.",
    ));
    let center = FrequencyDisplay::new(1.25);
    center.set_tooltip_text(Some(
        "Centre frequency of the receiver hardware. Changed like the tuned frequency.",
    ));

    let mode_names = gtk::StringList::new(&[]);
    let mode = gtk::DropDown::new(Some(mode_names.clone()), gtk::Expression::NONE);
    mode.set_tooltip_text(Some("Demodulator"));
    mode.set_valign(gtk::Align::Center);

    let volume = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 1.0, 0.01);
    volume.set_value(args.volume.clamp(0.0, 1.0));
    volume.set_draw_value(false);
    volume.set_width_request(160);
    volume.set_tooltip_text(Some("Volume"));

    let panel = SidePanel::new();
    let panel_toggle = gtk::ToggleButton::new();
    panel_toggle.set_icon_name("sidebar-show-symbolic");
    panel_toggle.set_active(true);
    panel_toggle.set_valign(gtk::Align::Center);
    panel_toggle.set_tooltip_text(Some("Show or hide the settings panel"));
    panel_toggle.connect_toggled(glib::clone!(
        #[strong]
        panel,
        move |toggle| panel.set_revealed(toggle.is_active())
    ));
    let controls = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    controls.set_margin_start(8);
    controls.set_margin_end(8);
    controls.set_margin_top(6);
    controls.set_margin_bottom(6);
    // What is heard, large and first; what the hardware is set to, smaller
    // and apart. Each has its caption, so neither can be taken for the other.
    let captioned = |caption: &str, display: &FrequencyDisplay| {
        let label = gtk::Label::new(Some(caption));
        label.set_xalign(0.0);
        label.add_css_class("caption");
        label.add_css_class("dim-label");
        let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
        column.set_valign(gtk::Align::Center);
        column.append(&label);
        column.append(display);
        column
    };
    let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    spacer.set_hexpand(true);
    controls.append(&panel_toggle);
    controls.append(&captioned("TUNED  ·  Hz", &tuned));
    // The mode belongs to the tuned channel, so it sits beside it.
    controls.append(&mode);
    controls.append(&spacer);
    controls.append(&captioned("RECEIVER CENTRE  ·  Hz", &center));
    controls.append(&gtk::Label::new(Some("Volume")));
    controls.append(&volume);

    let status = gtk::Label::new(Some("Connecting to the engine…"));
    status.set_xalign(0.0);
    status.set_margin_start(8);
    status.set_margin_end(8);
    status.set_margin_top(4);
    status.set_margin_bottom(4);
    status.set_ellipsize(gtk::pango::EllipsizeMode::End);

    let layout = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let body = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    body.set_vexpand(true);
    body.append(panel.widget());
    body.append(&gtk::Separator::new(gtk::Orientation::Vertical));
    body.append(&display);
    layout.append(&controls);
    layout.append(&body);
    layout.append(&status);

    // Sound card, unless told otherwise. Without one the display still works.
    let codec = match args.codec {
        Some(Codec::Pcm) => AudioCodec::Pcm16,
        Some(Codec::Opus) => AudioCodec::Opus {
            bitrate: OPUS_BITRATE,
        },
        None if matches!(endpoint, Endpoint::Tcp(_)) => AudioCodec::Opus {
            bitrate: OPUS_BITRATE,
        },
        None => AudioCodec::Pcm16,
    };
    let audio = if args.no_audio {
        None
    } else {
        AudioOutput::open()
            .inspect_err(|reason| eprintln!("hugin-gtk: no audio output: {reason}"))
            .ok()
    };
    let sink = audio.as_ref().map(AudioOutput::sink);
    if let Some(sink) = &sink {
        sink.set_volume(volume_gain(args.volume));
    }

    let playback = sink.clone().map(|sink| Playback { sink, codec });
    let (to_engine, ui_events) = net::spawn(endpoint, playback);
    let ui = Rc::new(Ui {
        args,
        to_engine,
        area: area.clone(),
        scales: scales.clone(),
        status,
        tuned: tuned.clone(),
        center: center.clone(),
        shown_center: Cell::new(None),
        panel: Rc::clone(&panel),
        fixed_levels: Cell::new(None),
        mode: mode.clone(),
        mode_names,
        _audio: audio,
        sink,
        codec,
        renderer: RefCell::new(None),
        view: Cell::new(None),
        db_range: Cell::new(INITIAL_DB_RANGE),
        state: RefCell::new(EngineState::default()),
        demods: RefCell::new(Vec::new()),
        selected: Cell::new(None),
        creating: Cell::new(false),
        syncing_mode: Cell::new(false),
        spectrum_subscribed: Cell::new(false),
        next_req: Cell::new(1),
        pointer: Cell::new(None),
        press: Cell::new(None),
        tune_scroll: Cell::new(0.0),
        fault: RefCell::new(String::new()),
        refusal: RefCell::new(String::new()),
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
        move |_, _, _| ui.subscribe_spectrum()
    ));

    tuned.on_change(glib::clone!(
        #[strong]
        ui,
        move |hz| ui.tune_anywhere(hz)
    ));
    center.on_change(glib::clone!(
        #[strong]
        ui,
        move |hz| ui.send(Command::SetCenter(hz))
    ));
    panel.on_action(glib::clone!(
        #[strong]
        ui,
        move |action| ui.on_panel(action)
    ));
    mode.connect_selected_notify(glib::clone!(
        #[strong]
        ui,
        move |_| {
            if ui.syncing_mode.get() {
                return;
            }
            if let (Some(id), Some(demod)) = (ui.selected.get(), ui.chosen_demod()) {
                ui.send(Command::SetChannelDemod(id, demod));
            }
        }
    ));
    volume.connect_value_changed(glib::clone!(
        #[strong]
        ui,
        move |volume| {
            if let Some(sink) = &ui.sink {
                sink.set_volume(volume_gain(volume.value()));
            }
        }
    ));

    // Scroll zooms around the pointer. With Shift it tunes the channel in
    // fine steps, with Ctrl in coarse ones; wheel up is up in frequency.
    let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::BOTH_AXES);
    scroll.connect_scroll(glib::clone!(
        #[strong]
        ui,
        move |scroll, dx, dy| {
            let modifiers = scroll.current_event_state();
            let step = if modifiers.contains(gdk::ModifierType::CONTROL_MASK) {
                Some(COARSE_TUNE_HZ)
            } else if modifiers.contains(gdk::ModifierType::SHIFT_MASK) {
                Some(FINE_TUNE_HZ)
            } else {
                None
            };
            match step {
                // Some systems turn Shift+wheel into sideways scrolling.
                Some(step) => ui.on_tune_scroll(if dy != 0.0 { dy } else { dx }, step),
                None => {
                    if let Some(mut view) = ui.view.get() {
                        let width = ui.area.width().max(1) as f64;
                        let x = ui.pointer.get().map_or(0.5, |(x, _)| x / width);
                        view.zoom(x, 1.25f64.powf(dy), ui.max_span());
                        ui.set_view(view);
                    }
                }
            }
            glib::Propagation::Stop
        }
    ));
    display.add_controller(scroll);

    // Drag to pan; a press without movement is a click, which tunes.
    let drag = gtk::GestureDrag::new();
    drag.connect_drag_begin(glib::clone!(
        #[strong]
        ui,
        move |_, x, _| ui.press.set(ui.view.get().map(|view| (view, x)))
    ));
    drag.connect_drag_update(glib::clone!(
        #[strong]
        ui,
        move |_, dx, dy| {
            if dx.abs() < CLICK_SLOP && dy.abs() < CLICK_SLOP {
                return;
            }
            if let Some((mut view, _)) = ui.press.get() {
                view.pan(dx / ui.area.width().max(1) as f64);
                ui.set_view(view);
            }
        }
    ));
    drag.connect_drag_end(glib::clone!(
        #[strong]
        ui,
        move |_, dx, dy| {
            if dx.abs() < CLICK_SLOP
                && dy.abs() < CLICK_SLOP
                && let Some((_, x)) = ui.press.take()
            {
                ui.on_click(x);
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
            ui.update_scales();
        }
    ));
    motion.connect_leave(glib::clone!(
        #[strong]
        ui,
        move |_| {
            ui.pointer.set(None);
            ui.update_scales();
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
    let app = gtk::Application::builder()
        .application_id("se.hugin.Gtk")
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    app.connect_activate(move |app| build(app, args.clone()));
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

    #[test]
    fn level_range_follows_floor_and_peak() {
        // Noise at -100 dBFS with one signal at -30 dBFS.
        let mut row = vec![SpectrumFrame::quantize(-100.0); 1000];
        row[500] = SpectrumFrame::quantize(-30.0);
        let (low, high) = level_range(&row).unwrap();
        assert!(
            (low + 110.0).abs() < 1.0 && (high + 20.0).abs() < 1.0,
            "{low}..{high}"
        );

        // A quiet band still gets a usable span.
        let quiet = vec![SpectrumFrame::quantize(-100.0); 1000];
        let (low, high) = level_range(&quiet).unwrap();
        assert!((high - low - 60.0).abs() < 0.01);

        // Bins outside the receiver's band are ignored.
        assert_eq!(level_range(&[0; 100]), None);
        let mut edge = vec![0u8; 500];
        edge.extend(quiet);
        assert_eq!(level_range(&edge).map(|r| r.0.round()), Some(-110.0));
    }

    #[test]
    fn tuning_steps_land_on_the_grid() {
        assert_eq!(tune_step(7_200_000.0, 1, 10.0), 7_200_010.0);
        assert_eq!(tune_step(7_200_000.0, -3, 10.0), 7_199_970.0);
        assert_eq!(tune_step(7_200_000.0, 2, 1000.0), 7_202_000.0);
        // From off the grid, the first step only goes as far as the grid.
        assert_eq!(tune_step(7_200_437.0, 1, 1000.0), 7_201_000.0);
        assert_eq!(tune_step(7_200_437.0, -1, 1000.0), 7_200_000.0);
        assert_eq!(tune_step(7_200_437.0, -2, 1000.0), 7_199_000.0);
        assert_eq!(tune_step(7_200_433.0, 1, 10.0), 7_200_440.0);
    }

    #[test]
    fn volume_curve() {
        assert_eq!(volume_gain(0.0), 0.0);
        assert!((volume_gain(std::f64::consts::FRAC_1_SQRT_2) - 1.0).abs() < 1e-6);
        assert_eq!(volume_gain(1.0), 2.0);
        assert_eq!(volume_gain(7.0), 2.0);
    }
}
