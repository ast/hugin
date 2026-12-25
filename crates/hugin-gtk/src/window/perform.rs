//! What each action does.

use super::Window;
use crate::actions::Act;
use crate::display_settings::DisplaySettings;
use crate::format::format_hz;
use crate::net::NetRequest;
use crate::palette::Palette;
use crate::{about, shortcuts};
use gtk::glib;
use gtk::prelude::*;
use hugin_bandplan::{BOOKMARKS_FILE, Bookmarks, Kind, Station, UtcTime};
use hugin_proto::{Command, WindowKind};
use hugin_types::ParamValue;

/// Change of the view's width by `zoom-in` and `zoom-out`.
const ZOOM_STEP: f64 = 1.5;

impl Window {
    /// Carries out an action, and shows what came of it.
    pub(super) fn perform(&self, act: Act) {
        let session = &self.session;
        match act {
            Act::Tune(hz) => self.tune_to(hz),
            Act::TuneStep(hz) => {
                if let Some(to) = session.stepped(hz.signum(), hz.abs() as f64) {
                    self.tune_to(to);
                }
            }
            Act::TuneHere => {
                if let Some(hz) = self.view.here_hz() {
                    self.tune_to(hz);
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
            Act::Engine(text) => match text.parse::<hugin_client::EngineRef>() {
                Ok(engine) => self.switch_engine(engine),
                Err(reason) => eprintln!("hugin-gtk: {reason}"),
            },
            Act::EngineTrust(fingerprint) => {
                // Only an answer to the question that is up, about the
                // key it shows; the network thread checks the same of
                // the key it holds.
                if self.asking_about.borrow().as_deref() == Some(fingerprint.trim()) {
                    self.question_settled();
                    self.session.set_fault(String::new());
                    self.session.waiting("Connecting to the engine".to_string());
                    let _ = self.to_net.send(NetRequest::Trust(fingerprint));
                } else {
                    eprintln!(
                        "hugin-gtk: no engine with the key {fingerprint} is being asked about"
                    );
                }
            }
            Act::Palette(name) => match Palette::parse(&name) {
                Some(palette) => {
                    let mut display = self.view.display();
                    display.palette = palette;
                    self.set_display(display);
                }
                None => eprintln!("hugin-gtk: there is no palette '{name}'"),
            },
            Act::PeakHold(hold) => {
                let mut display = self.view.display();
                display.peak_hold = hold;
                self.set_display(display);
            }
            Act::PeakClear => self.view.clear_peak(),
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
            Act::Bands(shown) => self.set_annotations(|annotations| annotations.bands = shown),
            Act::Labels(shown) => self.set_annotations(|annotations| annotations.labels = shown),
            Act::BandAt(hz) => {
                let band = self
                    .plan
                    .borrow()
                    .band_at(hz)
                    .map(|band| (band.lo_hz, band.hi_hz));
                match band {
                    Some((lo_hz, hi_hz)) => {
                        self.go_to_band(lo_hz, hi_hz);
                        return;
                    }
                    None => eprintln!("hugin-gtk: {hz} Hz is in no band of the plan"),
                }
            }
            Act::BandStep(steps) => {
                if let Some(band) = self.stepped(steps, |plan, hz, up| {
                    plan.next_band(hz, up).map(|band| band.lo_hz)
                }) {
                    self.tune_station(band, None);
                    return;
                }
            }
            Act::StationStep(steps) => {
                let plan = self.plan.borrow().clone();
                let now = UtcTime::now();
                let station = self
                    .stepped(steps, |plan, hz, up| {
                        plan.next_station(hz, up, now)
                            .map(|station| station.freq_hz)
                    })
                    .and_then(|hz| plan.station_near(hz, 0.5, now).cloned());
                if let Some(station) = station {
                    self.tune_station(station.freq_hz, station.mode.as_deref());
                    return;
                }
            }
            Act::BookmarkAdd(name) => {
                if let Some(channel) = session.channel() {
                    let name = match name.trim() {
                        "" => format_hz(channel.freq_hz, 10.0),
                        name => name.to_string(),
                    };
                    // "hugin.demod.usb" is "usb" where a mode is named.
                    let mode = channel.demod.rsplit('.').next().map(str::to_string);
                    self.change_bookmarks(|bookmarks| {
                        bookmarks.add(Station {
                            freq_hz: channel.freq_hz,
                            name,
                            mode,
                            kind: Kind::Bookmark,
                            note: String::new(),
                            schedule: None,
                        });
                    });
                }
            }
            Act::BookmarkRemove => {
                if let Some(hz) = self.tuned_hz() {
                    self.change_bookmarks(|bookmarks| {
                        bookmarks.remove(hz);
                    });
                }
            }
            Act::PlanReload => self.load_plan(),
            Act::DataUpdate => {
                self.fetch_schedules(true);
                self.fetch_weather(true);
            }
            Act::Menu => {
                self.view.open_menu();
                return;
            }
            Act::FocusDisplay => {
                self.close_menu();
                self.view.focus();
            }
            // Asked for again, a window that is up is put away.
            Act::Shortcuts => {
                self.beside(&self.shortcuts, |main| {
                    shortcuts::show(main, &self.bindings)
                });
                return;
            }
            Act::About => {
                self.beside(&self.about, about::show);
                return;
            }
            Act::Quit => {
                self.save_now();
                self.app.quit();
                return;
            }
        }
        self.refresh();
    }

    /// The frequency `steps` steps of `next` from where the channel is
    /// tuned, or from the receiver's centre without a channel: as far as
    /// the band plan goes.
    fn stepped(
        &self,
        steps: i32,
        next: impl Fn(&hugin_bandplan::Plan, f64, bool) -> Option<f64>,
    ) -> Option<f64> {
        let plan = self.plan.borrow();
        let start = self
            .tuned_hz()
            .or(self.session.band().map(|(center, _)| center))?;
        let mut hz = start;
        for _ in 0..steps.unsigned_abs().min(1000) {
            match next(&plan, hz, steps > 0) {
                Some(further) => hz = further,
                None => break,
            }
        }
        (hz != start).then_some(hz)
    }

    /// Changes the bookmarks file and shows what it holds now. The file
    /// is read first, so that what was written into it by hand stays; one
    /// that cannot be understood is left alone.
    fn change_bookmarks(&self, change: impl FnOnce(&mut Bookmarks)) {
        let (mut bookmarks, problem) = Bookmarks::load(&self.config_dir().join(BOOKMARKS_FILE));
        if let Some(problem) = problem {
            eprintln!("hugin-gtk: bookmarks not changed: {problem}");
            return;
        }
        change(&mut bookmarks);
        if let Err(reason) = bookmarks.save() {
            eprintln!(
                "hugin-gtk: cannot save {}: {reason}",
                bookmarks.path().display()
            );
        }
        self.load_plan();
    }

    /// Brings up a window beside the main one, or closes it if it is
    /// up already. `kept` remembers it while it is.
    fn beside(
        &self,
        kept: &glib::WeakRef<gtk::Window>,
        show: impl FnOnce(&gtk::Window) -> gtk::Window,
    ) {
        if let Some(open) = kept.upgrade().filter(|window| window.is_visible()) {
            open.close();
            kept.set(None);
        } else if let Some(main) = self
            .app
            .windows()
            .into_iter()
            .find(|window| window.is::<gtk::ApplicationWindow>())
        {
            kept.set(Some(&show(&main)));
        }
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
        self.top_bar.show_volume(position, muted);
    }
}
