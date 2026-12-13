//! What each action does.

use super::Window;
use crate::actions::Act;
use crate::display_settings::DisplaySettings;
use gtk::prelude::*;
use hugin_proto::{Command, WindowKind};
use hugin_types::ParamValue;

/// Change of the view's width by `zoom-in` and `zoom-out`.
const ZOOM_STEP: f64 = 1.5;

impl Window {
    /// Carries out an action, and shows what came of it.
    pub(super) fn perform(&self, act: Act) {
        let session = &self.session;
        match act {
            Act::Tune(hz) => session.tune_anywhere(hz),
            Act::TuneStep(hz) => session.tune_steps(hz.signum(), hz.abs() as f64),
            Act::TuneHere => {
                if let Some(hz) = self.view.here_hz() {
                    session.tune_anywhere(hz);
                }
            }
            Act::Center(hz) => session.send(Command::SetCenter(hz)),
            Act::CenterHere => {
                if let Some(hz) = self.view.here_hz() {
                    session.send(Command::SetCenter(hz));
                }
            }
            Act::CenterOnChannel => {
                if let Some(channel) = session.channel() {
                    session.send(Command::SetCenter(channel.freq_hz));
                }
            }
            Act::Mode(name) => match session.resolve_mode(&name) {
                Some(id) => session.set_mode(id),
                None => eprintln!("hugin-gtk: there is no mode '{name}'"),
            },
            Act::ModeNext => session.cycle_mode(1),
            Act::ModePrevious => session.cycle_mode(-1),
            Act::Preset(label) => match session.preset_called(&label) {
                Some(index) => session.use_preset(index),
                None => eprintln!("hugin-gtk: this mode has no preset '{label}'"),
            },
            Act::PresetWider => session.step_preset(1),
            Act::PresetNarrower => session.step_preset(-1),
            Act::ChannelParam(id, value) => {
                session.set_channel_param(id, ParamValue::from_text(&value))
            }
            Act::ChannelParamStep(id, steps) => session.step_channel_param(&id, steps),
            Act::DeviceParam(id, value) => {
                session.set_device_param(id, ParamValue::from_text(&value))
            }
            Act::DeviceParamStep(id, steps) => session.step_device_param(&id, steps),
            Act::Zoom(factor) => {
                if factor.is_finite() && factor > 0.0 {
                    self.view.zoom_by(factor);
                }
            }
            Act::ZoomIn => self.view.zoom_by(1.0 / ZOOM_STEP),
            Act::ZoomOut => self.view.zoom_by(ZOOM_STEP),
            Act::ViewAll => self.view.show_all(),
            Act::ViewChannel => {
                if let Some(channel) = session.channel() {
                    self.view.center_on(channel.freq_hz);
                }
            }
            Act::Pan(share) => {
                if share.is_finite() {
                    self.view.pan_by(share);
                }
            }
            Act::FitLevels => {
                if let Some(display) = self.view.fitted(self.view.display()) {
                    self.set_display(display);
                }
            }
            Act::ResetDisplay => {
                let display = DisplaySettings::default();
                self.set_display(self.view.fitted(display).unwrap_or(display));
            }
            Act::RefStep(db) => self.set_display(self.view.display().shifted(db as f32)),
            Act::RangeStep(db) => {
                let mut display = self.view.display();
                display.spectrum_range_db += db as f32;
                self.set_display(display.normalized());
            }
            Act::Decay(db_per_s) => {
                let mut display = self.view.display();
                display.decay_db_per_s = db_per_s as f32;
                self.set_display(display.normalized());
            }
            Act::Panel(revealed) => {
                self.panel.set_revealed(revealed);
                self.top_bar.show_panel_revealed(revealed);
                let mut settings = self.settings.get();
                settings.panel_revealed = revealed;
                self.keep(settings);
            }
            Act::Stream(true) => session.send(Command::StartStream),
            Act::Stream(false) => session.send(Command::StopStream),
            Act::SampleRate(hz) => session.send(Command::SetSampleRate(hz)),
            Act::FftSize(size) => {
                if let Ok(size) = u32::try_from(size) {
                    session.set_spectrum(|spectrum| spectrum.fft_size = size);
                }
            }
            Act::RowsPerSecond(rows) => {
                session.set_spectrum(|spectrum| spectrum.rows_per_s = rows as f32)
            }
            Act::Window(name) => {
                let window = match name.to_lowercase().replace('_', "-").as_str() {
                    "hann" => Some(WindowKind::Hann),
                    "hamming" => Some(WindowKind::Hamming),
                    "blackman-harris" | "blackmanharris" => Some(WindowKind::BlackmanHarris),
                    _ => None,
                };
                match window {
                    Some(window) => session.set_spectrum(|spectrum| spectrum.window = window),
                    None => eprintln!("hugin-gtk: there is no window '{name}'"),
                }
            }
            Act::Volume(position) => self.set_volume(position, self.muted.get()),
            Act::VolumeStep(hundredths) => {
                // Turning it up is wanting to hear something.
                let position = self.volume.get() + hundredths as f64 / 100.0;
                self.set_volume(position, self.muted.get() && hundredths <= 0);
            }
            Act::Mute(muted) => self.set_volume(self.volume.get(), muted),
            Act::Menu => {
                self.view.open_menu();
                return;
            }
            Act::FocusDisplay => {
                self.close_menu();
                self.view.focus();
            }
            Act::Quit => {
                self.save_now();
                self.app.quit();
                return;
            }
        }
        self.refresh();
    }

    fn set_volume(&self, position: f64, muted: bool) {
        let position = if position.is_finite() {
            position.clamp(0.0, 1.0)
        } else {
            self.volume.get()
        };
        self.volume.set(position);
        self.muted.set(muted);
        self.session.set_volume(if muted { 0.0 } else { position });
        self.top_bar.show_volume(position);
    }
}
