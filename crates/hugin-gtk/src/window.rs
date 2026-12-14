//! The main window: lays out the widgets and connects them to the session.
//! What the user does in a widget becomes a call on the session; what the
//! engine reports is shown by the widgets.

use crate::actions::{Act, ActionStatus, Actions};
use crate::annotation_settings::AnnotationSettings;
use crate::args::{Args, Codec};
use crate::context_menu::{self, MenuContent};
use crate::display_settings::DisplaySettings;
use crate::format::volume_gain;
use crate::found::{self, Found};
use crate::identify::{Identified, Subject};
use crate::keys::{self, Binding, Scope};
use crate::net::{self, Playback, SPECTRUM_SUB, UiEvent};
use crate::session::Session;
use crate::settings::Settings;
use crate::side_panel::{PanelAction, SidePanel};
use crate::spectrum_view::{MAX_MARKERS, Marker, SpectrumView, ViewAction};
use crate::status_bar::StatusBar;
use crate::top_bar::{TopBar, TopBarAction};
use gtk::prelude::*;
use gtk::{gdk, glib};
use hugin_bandplan::{Plan, SEEN_FILE, SeenLog, UtcTime};
use hugin_client::AudioOutput;
use hugin_data::{EibiCache, Fetched, SigidCache, SwpcCache};
use hugin_prop::{Report, SpaceWeather};
use hugin_proto::{AudioCodec, ChannelStatus, Endpoint, ServerMsg, WindowKind};
use hugin_sigid::Catalog;
use hugin_types::Location;
use std::cell::{Cell, OnceCell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

const OPUS_BITRATE: u32 = 32_000;

/// Spectrum rows to let pass before the levels are fitted on first use:
/// about a second, so that the engine's FFT has filled.
const FIT_AFTER_ROWS: u32 = 25;

/// How long settings wait for further changes before they are written.
const SAVE_DELAY: Duration = Duration::from_millis(500);

mod perform;

/// Seconds to wait after a fetch that failed before trying again.
const WEATHER_RETRY_S: i64 = 600;

/// How a fetch in the background went.
enum FetchOutcome {
    Schedules(Result<Fetched, String>),
    Weather(Result<SpaceWeather, String>),
    Catalog(Result<Catalog, String>),
}

pub struct Window {
    app: gtk::Application,
    /// The program's actions; set once the window exists to carry them out.
    actions: OnceCell<Actions>,
    /// Which keys do what.
    bindings: Vec<Binding>,
    /// The menu on the display, while it is up.
    menu: RefCell<Option<gtk::PopoverMenu>>,
    /// Volume control position, 0 to 1, and whether sound is off for now.
    volume: Cell<f64>,
    muted: Cell<bool>,
    args: Args,
    session: Session,
    top_bar: TopBar,
    view: SpectrumView,
    panel: SidePanel,
    status_bar: StatusBar,
    settings: Cell<Settings>,
    settings_path: PathBuf,
    /// What is known about frequencies: bands, stations, bookmarks.
    plan: RefCell<Rc<Plan>>,
    /// The signals the engine found last, with what is known of each.
    found: RefCell<Rc<Vec<Found>>>,
    /// Where signals have been seen before.
    seen: RefCell<SeenLog>,
    /// Where a fetch in the background reports how it went.
    fetched: async_channel::Sender<FetchOutcome>,
    /// A fetch of the schedules is under way.
    fetching: Cell<bool>,
    /// A fetch of the space weather is under way, and when one was last
    /// begun.
    fetching_weather: Cell<bool>,
    weather_tried_at: Cell<i64>,
    /// When a fetch of the schedules was last begun.
    schedules_tried_at: Cell<i64>,
    /// Why the last fetch of the schedules, and of the space weather,
    /// failed; empty if it did not.
    schedules_problem: RefCell<String>,
    weather_problem: RefCell<String>,
    /// The space weather and when it was fetched, if it has been.
    weather: Cell<Option<(SpaceWeather, UtcTime)>>,
    /// The kinds of signal that are known, once that has been fetched.
    catalog: RefCell<Option<Rc<Catalog>>>,
    /// Where the identification last asked for stands.
    identified: RefCell<Identified>,
    /// The place and the minute the conditions were last shown for.
    conditions_for: Cell<(Option<Location>, i64)>,
    /// The ten seconds the band plan was last shown for: the beacons
    /// change with them, and stations come and go by the minute.
    plan_shown_at: Cell<i64>,
    /// Rows received while the levels were still to be fitted.
    rows_seen: Cell<u32>,
    /// Changed settings are waiting to be written.
    save_pending: Cell<bool>,
    /// Keeps the sound card open.
    _audio: Option<AudioOutput>,
}

impl Window {
    /// Builds the window, connects to the engine and shows the window.
    pub fn open(app: &gtk::Application, args: Args) -> Rc<Window> {
        let endpoint = args.connect.clone().unwrap_or_else(Endpoint::default_unix);

        // Sound card, unless told otherwise. Without one the display still
        // works.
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

        let settings_path = Settings::path();
        let settings = Settings::load(&settings_path);
        let (bindings, problems) = keys::load(&keys::path());
        for problem in problems {
            eprintln!("hugin-gtk: {problem}");
        }

        let (fetched, fetches) = async_channel::unbounded();
        let (seen, problem) =
            SeenLog::load(&hugin_bandplan::data_dir().join(SEEN_FILE), UtcTime::now());
        if let Some(problem) = problem {
            eprintln!("hugin-gtk: the log of signals seen is not used: {problem}");
        }
        let window = Rc::new(Window {
            app: app.clone(),
            actions: OnceCell::new(),
            bindings,
            menu: RefCell::new(None),
            volume: Cell::new(args.volume.clamp(0.0, 1.0)),
            muted: Cell::new(false),
            session: Session::new(to_engine, sink, codec, !args.no_audio),
            top_bar: TopBar::new(),
            view: SpectrumView::new(),
            panel: SidePanel::new(),
            status_bar: StatusBar::new(),
            settings: Cell::new(settings),
            settings_path,
            plan: RefCell::new(Rc::default()),
            found: RefCell::new(Rc::default()),
            seen: RefCell::new(seen),
            fetched,
            fetching: Cell::new(false),
            fetching_weather: Cell::new(false),
            weather_tried_at: Cell::new(0),
            schedules_tried_at: Cell::new(0),
            schedules_problem: RefCell::new(String::new()),
            weather_problem: RefCell::new(String::new()),
            weather: Cell::new(SwpcCache::new(&hugin_bandplan::cache_dir()).load()),
            catalog: RefCell::new(
                SigidCache::new(&hugin_bandplan::cache_dir())
                    .load()
                    .map(Rc::new),
            ),
            identified: RefCell::new(Identified::Idle),
            conditions_for: Cell::new((None, 0)),
            plan_shown_at: Cell::new(0),
            rows_seen: Cell::new(0),
            save_pending: Cell::new(false),
            _audio: audio,
            args,
        });

        // What the command line asks for is shown, but only kept if the
        // user then changes something.
        let mut display = settings.display;
        if let Some(reference) = window.args.reference {
            display.spectrum_ref_db = reference;
        }
        if let Some(range) = window.args.range {
            display.spectrum_range_db = range;
        }
        let display = display.normalized();
        window.view.set_display(display);
        window.panel.show_display(display);
        window.view.set_annotations(settings.annotations);
        window.load_plan();
        window.panel.set_revealed(settings.panel_revealed);
        window.top_bar.show_panel_revealed(settings.panel_revealed);
        window.top_bar.show_volume(window.volume.get());

        // From here on whatever can be done is an action, carried out by
        // `perform`: for menus, keys, scripts and the controls alike.
        let actions = Actions::install(
            app,
            glib::clone!(
                #[weak]
                window,
                move |act| window.perform(act)
            ),
        );
        let _ = window.actions.set(actions);
        window.bind_keys();
        window.view.set_start(window.args.center, window.args.span);

        window.top_bar.on_action(glib::clone!(
            #[weak]
            window,
            move |action| window.on_top_bar(action)
        ));
        window.view.on_action(glib::clone!(
            #[weak]
            window,
            move |action| window.on_view(action)
        ));
        window.panel.on_action(glib::clone!(
            #[weak]
            window,
            move |action| window.on_panel(action)
        ));

        let body = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        body.set_vexpand(true);
        body.append(&window.panel);
        body.append(&gtk::Separator::new(gtk::Orientation::Vertical));
        body.append(&window.view);
        let layout = gtk::Box::new(gtk::Orientation::Vertical, 0);
        layout.append(&window.top_bar);
        layout.append(&body);
        layout.append(&window.status_bar);

        let toplevel = gtk::ApplicationWindow::builder()
            .application(app)
            .title("Hugin")
            .default_width(1200)
            .default_height(700)
            .child(&layout)
            .build();
        // The toplevel keeps the window's logic alive, and writes what has
        // not been written yet when it closes.
        toplevel.connect_close_request(glib::clone!(
            #[strong]
            window,
            move |_| {
                window.save_now();
                glib::Propagation::Proceed
            }
        ));

        glib::spawn_future_local(glib::clone!(
            #[weak]
            window,
            async move {
                while let Ok(event) = ui_events.recv().await {
                    window.on_event(event);
                }
            }
        ));

        glib::spawn_future_local(glib::clone!(
            #[weak]
            window,
            async move {
                while let Ok(outcome) = fetches.recv().await {
                    window.on_fetched(outcome);
                }
            }
        ));
        if settings.fetch {
            window.fetch_schedules(false);
            window.fetch_weather(false);
        }
        window.show_conditions();
        window.session.find_signals(settings.signals);
        window.show_signals();

        window.save_periodically();
        window.watch_audio();
        window.sync_actions();
        toplevel.present();
        // Keys bound to the display work from the start.
        window.view.focus();
        window
    }

    fn on_event(&self, event: UiEvent) {
        match event {
            UiEvent::Connected(welcome) => {
                self.session
                    .connected(*welcome, self.args.mode.as_deref(), self.args.tune);
                self.top_bar.set_modes(&self.session.demods());
                self.refresh();
            }
            // A report of signals changes nothing else, and comes every
            // second: only what shows the signals is brought up to date.
            UiEvent::Msg(msg @ ServerMsg::Signals { .. }) => {
                self.session.handle(msg);
                self.on_signals();
            }
            UiEvent::Msg(msg) => {
                let about_spectrum = self.session.handle(msg);
                self.refresh();
                // The number of bins worth asking for depends on the FFT.
                if about_spectrum {
                    self.subscribe_spectrum();
                }
            }
            UiEvent::Spectrum(header, frame) => {
                if header.sub == SPECTRUM_SUB {
                    self.view.push_row(&frame);
                    self.fit_on_first_use();
                }
            }
            UiEvent::Disconnected(reason) => {
                self.session
                    .set_fault(format!("Not connected to the engine: {reason}"));
                self.refresh();
            }
        }
    }

    /// Shows the session's state in every widget.
    fn refresh(&self) {
        let channel = self.session.channel();
        let band = self.session.band();

        if let Some(mode) = self.session.mode() {
            self.top_bar.show_mode(&mode);
        }
        // Without a channel the tuned display shows, dimmed, where one
        // would start: the receiver's centre.
        match &channel {
            Some(channel) => self.top_bar.show_tuned(
                channel.freq_hz,
                false,
                channel.status == ChannelStatus::OutOfBand,
            ),
            None => self
                .top_bar
                .show_tuned(band.map_or(0.0, |(center, _)| center), true, false),
        }
        self.top_bar.show_center(band.map(|(center, _)| center));

        let presets: Vec<String> = self
            .session
            .presets()
            .into_iter()
            .map(|preset| preset.label)
            .collect();
        let active = self.session.active_preset();
        self.top_bar
            .show_presets(&presets, active, channel.is_some());
        self.panel
            .show_state(&self.session.state(), channel.as_ref(), &presets, active);

        let selected = self.session.selected();
        let markers: Vec<Marker> = self
            .session
            .state()
            .channels
            .iter()
            .take(MAX_MARKERS)
            .map(|channel| Marker {
                low_hz: channel.freq_hz + channel.passband.0 as f64,
                high_hz: channel.freq_hz + channel.passband.1 as f64,
                center_hz: channel.freq_hz,
                selected: selected == Some(channel.id),
            })
            .collect();
        self.view.set_markers(markers);
        self.view.set_band(band);

        self.show_plan();
        self.panel
            .show_identified(&self.identified.borrow(), channel.is_some());
        // The engine may just have been told where it is.
        if self.place() != self.conditions_for.get().0 {
            self.show_conditions();
        }
        self.show_status();
        self.sync_actions();
    }

    /// Where the receiver is: as the settings say, else as its engine
    /// says.
    fn place(&self) -> Option<Location> {
        self.settings
            .get()
            .location
            .or(self.session.state().location)
    }

    /// Why nothing is fetched at all, if that is so.
    fn why_nothing_is_fetched(&self) -> Option<&'static str> {
        if self.args.offline {
            Some("Started with --offline: nothing is fetched.")
        } else if !self.settings.get().fetch {
            Some("Fetching is switched off (fetch = false in gtk.toml).")
        } else {
            None
        }
    }

    /// Why the space weather is missing or old, if there is something to
    /// say of that.
    fn why_no_weather(&self) -> String {
        let problem = self.weather_problem.borrow();
        match self.why_nothing_is_fetched() {
            Some(why) => why.to_string(),
            None if problem.is_empty() => String::new(),
            None => {
                format!("It could not be fetched, and is tried again every ten minutes: {problem}")
            }
        }
    }

    /// What there is to say of the broadcast schedules, if they are not
    /// simply there.
    fn schedules_note(&self) -> String {
        let cache = EibiCache::new(&hugin_bandplan::cache_dir(), UtcTime::now());
        let problem = self.schedules_problem.borrow();
        let at_hand = if cache.path().exists() {
            "Those at hand are used."
        } else {
            "Without them only the band plan's own frequencies are named."
        };
        if !problem.is_empty() {
            format!("The broadcast schedules could not be fetched. {at_hand} ({problem})")
        } else if !cache.path().exists() {
            match self.why_nothing_is_fetched() {
                Some(why) => format!("No broadcast schedules. {why}"),
                None => String::new(),
            }
        } else {
            String::new()
        }
    }

    /// Shows the conditions at the receiver as they are now.
    fn show_conditions(&self) {
        let now = UtcTime::now();
        let place = self.place();
        self.conditions_for.set((place, now.0.div_euclid(60)));
        let report =
            place.map(|place| Report::new(place, self.weather.get(), &self.plan.borrow(), now));
        self.panel
            .show_conditions(report.as_ref(), &self.why_no_weather());
        self.view
            .set_estimate(report.and_then(|report| report.estimate));
    }

    /// The directory the band plan files and the bookmarks are in: the
    /// one the settings are in.
    fn config_dir(&self) -> PathBuf {
        self.settings_path
            .parent()
            .map(PathBuf::from)
            .unwrap_or_default()
    }

    /// Reads the band plan for the region in the settings, and shows it.
    fn load_plan(&self) {
        let region = self.settings.get().annotations.region;
        let (plan, problems) = Plan::load(
            region,
            &self.config_dir(),
            &hugin_bandplan::cache_dir(),
            UtcTime::now(),
        );
        for problem in problems {
            eprintln!("hugin-gtk: band plan: {problem}");
        }
        let plan = Rc::new(plan);
        self.plan.replace(plan.clone());
        self.view.set_plan(plan);
        self.show_plan();
    }

    /// The frequency the channel is tuned to.
    fn tuned_hz(&self) -> Option<f64> {
        self.session.channel().map(|channel| channel.freq_hz)
    }

    /// Shows the band plan around the channel in the panel.
    fn show_plan(&self) {
        let plan = self.plan.borrow();
        let tuned = self.tuned_hz();
        let here = tuned.map(|hz| plan.describe(hz)).unwrap_or_default();
        let now = UtcTime::now();
        self.plan_shown_at.set(now.0.div_euclid(10));
        let stations = self
            .view
            .shown_hz()
            .map(|(lo, hi)| plan.on_air(lo, hi, now))
            .unwrap_or_default();
        self.panel.show_plan(
            &here,
            &stations,
            tuned.is_some(),
            self.settings.get().annotations,
            &self.schedules_note(),
        );
    }

    /// Shows the band plan as it is at this time of day, if that is not
    /// what is shown: every ten seconds, when the beacons change.
    fn keep_plan_current(&self) {
        let now = UtcTime::now();
        if now.0.div_euclid(10) != self.plan_shown_at.get() {
            self.view.refresh_plan();
            self.show_plan();
        }
        // The sun moves by the minute, and the space weather goes stale.
        if now.0.div_euclid(60) != self.conditions_for.get().1 {
            self.show_conditions();
            // What could not be had before may be had now.
            if self.settings.get().fetch {
                self.fetch_weather(false);
                self.fetch_schedules(false);
            }
        }
    }

    /// Fetches the space weather in the background, if what is at hand
    /// is missing or more than half an hour old, or `anyway`. Never when
    /// started with `--offline`, and not right after a try that failed.
    pub(super) fn fetch_weather(&self, anyway: bool) {
        let now = UtcTime::now().0;
        let cache = SwpcCache::new(&hugin_bandplan::cache_dir());
        let too_soon = now - self.weather_tried_at.get() < WEATHER_RETRY_S;
        if self.args.offline
            || self.fetching_weather.get()
            || (!anyway && (too_soon || cache.is_fresh()))
        {
            return;
        }
        self.fetching_weather.set(true);
        self.weather_tried_at.set(now);
        let report = self.fetched.clone();
        std::thread::spawn(move || {
            let _ = report.send_blocking(FetchOutcome::Weather(cache.update()));
        });
    }

    /// Fetches the season's broadcast schedules in the background, if
    /// those at hand are missing or old, or `anyway`. Never when started
    /// with `--offline`.
    pub(super) fn fetch_schedules(&self, anyway: bool) {
        if self.args.offline {
            if anyway {
                eprintln!("hugin-gtk: started with --offline: nothing is fetched");
            }
            return;
        }
        let now = UtcTime::now();
        let cache = EibiCache::new(&hugin_bandplan::cache_dir(), now);
        let too_soon = now.0 - self.schedules_tried_at.get() < WEATHER_RETRY_S;
        if self.fetching.get() || (!anyway && (too_soon || cache.is_fresh())) {
            return;
        }
        self.fetching.set(true);
        self.schedules_tried_at.set(now.0);
        let report = self.fetched.clone();
        std::thread::spawn(move || {
            let _ = report.send_blocking(FetchOutcome::Schedules(cache.update()));
        });
    }

    fn on_fetched(&self, outcome: FetchOutcome) {
        match outcome {
            FetchOutcome::Schedules(outcome) => {
                self.fetching.set(false);
                self.schedules_problem
                    .replace(outcome.as_ref().err().cloned().unwrap_or_default());
                match outcome {
                    Ok(fetched) if fetched.changed => {
                        eprintln!(
                            "hugin-gtk: fetched the schedules of {} transmissions to {}",
                            fetched.stations,
                            fetched.path.display()
                        );
                        self.load_plan();
                    }
                    Ok(_) => self.show_plan(),
                    Err(reason) => {
                        eprintln!("hugin-gtk: no new schedules: {reason}");
                        self.show_plan();
                    }
                }
            }
            FetchOutcome::Catalog(outcome) => match outcome {
                Ok(catalog) => {
                    self.catalog.replace(Some(Rc::new(catalog)));
                    // What was asked while there was none is answered now.
                    self.identify();
                }
                Err(reason) => self.set_identified(Identified::Failed(reason)),
            },
            FetchOutcome::Weather(outcome) => {
                self.fetching_weather.set(false);
                self.weather_problem
                    .replace(outcome.as_ref().err().cloned().unwrap_or_default());
                match outcome {
                    Ok(weather) => self.weather.set(Some((weather, UtcTime::now()))),
                    Err(reason) => eprintln!("hugin-gtk: no new space weather: {reason}"),
                }
                self.show_conditions();
            }
        }
    }

    fn show_status(&self) {
        let mut status = self.session.status();
        if let Some(hz) = self.tuned_hz() {
            status.band = self.plan.borrow().describe(hz).replace(" · ", ", ");
        }
        self.status_bar.show(&status);
    }

    /// Uses new settings for what of the band plan is shown.
    fn set_annotations(&self, change: impl FnOnce(&mut AnnotationSettings)) {
        let mut settings = self.settings.get();
        change(&mut settings.annotations);
        settings.annotations = settings.annotations.normalized();
        self.view.set_annotations(settings.annotations);
        self.keep(settings);
    }

    /// Takes in what the engine found: says what is known of each
    /// signal, notes them as seen, and shows them.
    fn on_signals(&self) {
        let now = UtcTime::now();
        let signals = self.session.signals();
        let found = found::classify(&signals, &self.plan.borrow(), &self.seen.borrow(), now);
        {
            let mut seen = self.seen.borrow_mut();
            for signal in &signals {
                seen.note(signal.peak_hz, now);
            }
        }
        self.found.replace(Rc::new(found));
        self.show_signals();
    }

    /// Says what the signal the channel is on may be, by the catalogue
    /// of known kinds of signal. Without a catalogue it is fetched first:
    /// asking for an identification is asking for that, and it happens at
    /// no other time.
    pub(super) fn identify(&self) {
        let Some(channel) = self.session.channel() else {
            return;
        };
        let catalog = self.catalog.borrow().clone();
        let Some(catalog) = catalog else {
            if self.args.offline {
                self.set_identified(Identified::Failed(
                    "Started with --offline: nothing is fetched. `hugin-ctl data signals` \
                     fetches the catalogue."
                        .to_string(),
                ));
            } else if *self.identified.borrow() != Identified::Fetching {
                self.set_identified(Identified::Fetching);
                let cache = SigidCache::new(&hugin_bandplan::cache_dir());
                let report = self.fetched.clone();
                std::thread::spawn(move || {
                    let _ = report.send_blocking(FetchOutcome::Catalog(cache.update(|_| {})));
                });
            }
            return;
        };
        let passband = (
            channel.freq_hz + channel.passband.0 as f64,
            channel.freq_hz + channel.passband.1 as f64,
        );
        let subject = Subject::of_channel(channel.freq_hz, passband, &self.found.borrow());
        self.set_identified(Identified::by(&catalog, subject));
    }

    fn set_identified(&self, identified: Identified) {
        self.identified.replace(identified);
        self.panel
            .show_identified(&self.identified.borrow(), self.session.channel().is_some());
    }

    /// Shows the signals found: all on the display, those in view in the
    /// panel.
    fn show_signals(&self) {
        let watching = self.settings.get().signals;
        let found = if watching {
            self.found.borrow().clone()
        } else {
            Rc::default()
        };
        let in_view: Vec<Found> = match self.view.shown_hz() {
            Some((lo, hi)) => found
                .iter()
                .filter(|found| found.hi_hz >= lo && found.lo_hz <= hi)
                .cloned()
                .collect(),
            None => Vec::new(),
        };
        self.panel.show_signals(&in_view, watching);
        self.view.set_found(found);
    }

    /// Tunes the channel to a frequency, wherever it is, and makes sure
    /// it can be seen. This is the one way the program tunes, whatever
    /// asked for it: a click, a key, a list, a script.
    ///
    /// The receiver is only moved when the frequency is out of its reach
    /// (`retune`). The view is left alone if the frequency is in it, and
    /// centred on the frequency if not, whether or not the receiver moved.
    fn tune_to(&self, freq_hz: f64) {
        let receiver_moved = self.session.tune_anywhere(freq_hz);
        self.view.show_tuned(freq_hz, receiver_moved);
    }

    /// Goes to a band: tunes to its middle, by the same rule as any
    /// tuning, and shows the whole of it, as far as the receiver's width
    /// allows.
    fn go_to_band(&self, lo_hz: f64, hi_hz: f64) {
        let middle = ((lo_hz + hi_hz) / 2.0 / 1000.0).round() * 1000.0;
        self.tune_to(middle);
        self.view.show_range(lo_hz, hi_hz);
        self.refresh();
    }

    /// Tunes to a known frequency, in its mode if it names one that
    /// there is.
    fn tune_station(&self, freq_hz: f64, mode: Option<&str>) {
        self.tune_to(freq_hz);
        if let Some(id) = mode.and_then(|mode| self.session.resolve_mode(mode))
            && self.session.mode().as_deref() != Some(id.as_str())
        {
            self.session.set_mode(id);
        }
        self.refresh();
    }

    /// Shows the program's state in its actions: what menus mark as chosen
    /// and scripts can read.
    fn sync_actions(&self) {
        let Some(actions) = self.actions.get() else {
            return;
        };
        let presets = self.session.presets();
        let window = match self.session.state().spectrum.window {
            WindowKind::Hann => "hann",
            WindowKind::Hamming => "hamming",
            WindowKind::BlackmanHarris => "blackman-harris",
        };
        actions.sync(&ActionStatus {
            mode: self.session.mode().unwrap_or_default(),
            preset: self
                .session
                .active_preset()
                .and_then(|index| presets.get(index))
                .map(|preset| preset.label.clone())
                .unwrap_or_default(),
            decay: self.view.display().decay_db_per_s as f64,
            window: window.to_string(),
            panel: self.settings.get().panel_revealed,
            streaming: self.session.streaming(),
            muted: self.muted.get(),
            bands: self.settings.get().annotations.bands,
            labels: self.settings.get().annotations.labels,
            signals: self.settings.get().signals,
            has_channel: self.session.channel().is_some(),
            has_device: self.session.band().is_some(),
        });
    }

    /// Puts the key bindings to work: those for anywhere on the
    /// application, those for the display on the display.
    fn bind_keys(&self) {
        let mut anywhere: Vec<(&str, Vec<&str>)> = Vec::new();
        let on_display = gtk::ShortcutController::new();
        for binding in &self.bindings {
            // Checked when they were loaded; the key itself only now, as
            // that takes GTK.
            let Ok((name, target)) = keys::parse_action(&binding.action) else {
                continue;
            };
            let Some(trigger) = gtk::ShortcutTrigger::parse_string(&binding.accel) else {
                eprintln!("hugin-gtk: '{}' is not a key", binding.accel);
                continue;
            };
            match binding.scope {
                Scope::Anywhere => match anywhere
                    .iter_mut()
                    .find(|(action, _)| *action == binding.action)
                {
                    Some((_, accels)) => accels.push(&binding.accel),
                    None => anywhere.push((&binding.action, vec![&binding.accel])),
                },
                Scope::Display => {
                    let action = gtk::NamedAction::new(&format!("app.{name}"));
                    let shortcut = gtk::Shortcut::new(Some(trigger), Some(action));
                    shortcut.set_arguments(target.as_ref());
                    on_display.add_shortcut(shortcut);
                }
            }
        }
        for (action, accels) in anywhere {
            self.app.set_accels_for_action(action, &accels);
        }
        self.view.add_controller(on_display);
    }

    /// The key bound to an action on the display, for showing in a menu.
    fn display_key(&self, name: &str, target: Option<&glib::Variant>) -> Option<String> {
        self.bindings
            .iter()
            .filter(|binding| binding.scope == Scope::Display)
            .find(|binding| {
                keys::parse_action(&binding.action)
                    .is_ok_and(|(bound, value)| bound == name && value.as_ref() == target)
            })
            .map(|binding| binding.accel.clone())
    }

    /// Brings up the menu at a spot on the display.
    fn show_menu(&self, x: f64, y: f64, freq_hz: f64) {
        self.close_menu();
        let modes: Vec<(String, String)> = self
            .session
            .demods()
            .iter()
            .map(|demod| (demod.id.clone(), demod.name.clone()))
            .collect();
        let has_channel = self.session.channel();
        let presets: Vec<String> = match &has_channel {
            Some(_) => self
                .session
                .presets()
                .into_iter()
                .map(|p| p.label)
                .collect(),
            None => Vec::new(),
        };
        let has_shape = has_channel
            .as_ref()
            .is_some_and(|channel| channel.params.iter().any(|(desc, _)| desc.id == "shape"));
        let model = context_menu::build(&MenuContent {
            freq_hz,
            modes: &modes,
            presets: &presets,
            has_shape,
            key: &|name, target| self.display_key(name, target),
        });

        let menu = gtk::PopoverMenu::from_model(Some(&model));
        menu.set_parent(&self.view);
        menu.set_has_arrow(false);
        menu.set_halign(gtk::Align::Start);
        menu.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        let view = self.view.downgrade();
        menu.connect_closed(move |menu| {
            // After the item that was chosen has done its thing, which
            // still needs to know where "here" is.
            let (menu, view) = (menu.clone(), view.clone());
            glib::idle_add_local_once(move || {
                if let Some(view) = view.upgrade() {
                    view.menu_closed();
                    view.focus();
                }
                menu.unparent();
            });
        });
        menu.popup();
        *self.menu.borrow_mut() = Some(menu);
    }

    fn close_menu(&self) {
        if let Some(menu) = self.menu.borrow_mut().take() {
            menu.popdown();
        }
    }

    fn subscribe_spectrum(&self) {
        if let Some(request) = self.view.spectrum_request(self.session.bin_hz()) {
            self.session.subscribe_spectrum(request);
        }
    }

    /// What the user does with a control is carried out as the action it
    /// stands for, so that a control, a key and a script do the same.
    fn on_top_bar(&self, action: TopBarAction) {
        self.perform(match action {
            TopBarAction::Tune(hz) => Act::Tune(hz),
            TopBarAction::Center(hz) => Act::Center(hz),
            TopBarAction::Mode(demod) => Act::Mode(demod),
            TopBarAction::Preset(index) => match self.session.presets().get(index) {
                Some(preset) => Act::Preset(preset.label.clone()),
                None => return,
            },
            TopBarAction::Volume(position) => Act::Volume(position),
            TopBarAction::PanelRevealed(revealed) => Act::Panel(revealed),
        });
    }

    fn on_view(&self, action: ViewAction) {
        match action {
            ViewAction::Tune(hz) => self.perform(Act::Tune(hz)),
            ViewAction::Station { freq_hz, mode } => self.tune_station(freq_hz, mode.as_deref()),
            ViewAction::TuneSteps { steps, step_hz } => {
                self.perform(Act::TuneStep(steps * step_hz as i32))
            }
            // Followed with the pointer, not asked for by name: these are
            // not actions.
            ViewAction::PassbandEdge { edge, freq_hz } => {
                self.session.move_passband_edge(edge, freq_hz);
                self.refresh();
            }
            ViewAction::Menu { x, y, freq_hz } => self.show_menu(x, y, freq_hz),
            ViewAction::ViewChanged => {
                self.subscribe_spectrum();
                // Other stations and signals are in view now.
                self.show_plan();
                self.show_signals();
            }
            ViewAction::Display(display) => {
                self.panel.show_display(display);
                self.keep_display(display);
                self.sync_actions();
            }
            ViewAction::Fault(fault) => {
                self.session.set_fault(fault);
                self.refresh();
            }
        }
    }

    /// Carries out what the user did in the settings panel.
    fn on_panel(&self, action: PanelAction) {
        match action {
            // The panel hands over values of the setting's own type, which
            // go to the engine as they are.
            PanelAction::ChannelParam(id, value) => {
                self.session.set_channel_param(id, value);
                self.refresh();
            }
            PanelAction::DeviceParam(id, value) => self.session.set_device_param(id, value),
            PanelAction::Preset(index) => {
                if let Some(preset) = self.session.presets().get(index) {
                    self.perform(Act::Preset(preset.label.clone()));
                }
            }
            PanelAction::Run(run) => self.perform(Act::Stream(run)),
            PanelAction::SampleRate(hz) => self.perform(Act::SampleRate(hz)),
            PanelAction::FftSize(fft_size) => self.perform(Act::FftSize(fft_size as i32)),
            PanelAction::Window(window) => self.session.set_spectrum(|s| s.window = window),
            PanelAction::RowsPerSecond(rows) => self.perform(Act::RowsPerSecond(rows as f64)),
            // The panel edits the display settings as a whole.
            PanelAction::Display(display) => {
                self.set_display(display);
                self.sync_actions();
            }
            PanelAction::FitLevels => self.perform(Act::FitLevels),
            PanelAction::ResetDisplay => self.perform(Act::ResetDisplay),
            PanelAction::Station { freq_hz, mode } => self.tune_station(freq_hz, mode.as_deref()),
            PanelAction::Bookmark => self.perform(Act::BookmarkAdd(String::new())),
            PanelAction::Bands(shown) => self.perform(Act::Bands(shown)),
            PanelAction::Labels(shown) => self.perform(Act::Labels(shown)),
            PanelAction::Signal(peak_hz) => self.tune_station(peak_hz.round(), None),
            PanelAction::FindSignals(wanted) => self.perform(Act::Signals(wanted)),
            PanelAction::Identify => self.perform(Act::Identify),
            // The band as the action finds it: the one its middle is in.
            PanelAction::Band { lo_hz, hi_hz } => self.perform(Act::BandAt((lo_hz + hi_hz) / 2.0)),
        }
    }

    /// A fixed scale has to start somewhere: the first time the program
    /// runs, the levels are fitted once to what the receiver delivers.
    /// After that they stay as they are until the user changes them.
    fn fit_on_first_use(&self) {
        let overridden = self.args.reference.is_some() || self.args.range.is_some();
        if self.settings.get().levels_chosen || overridden {
            return;
        }
        let rows = self.rows_seen.get() + 1;
        self.rows_seen.set(rows);
        if rows >= FIT_AFTER_ROWS
            && let Some(display) = self.view.fitted(self.view.display())
        {
            self.set_display(display);
        }
    }

    /// Uses new scales and layout everywhere.
    fn set_display(&self, display: DisplaySettings) {
        self.view.set_display(display);
        self.panel.show_display(display);
        self.keep_display(display);
    }

    fn keep_display(&self, display: DisplaySettings) {
        let mut settings = self.settings.get();
        settings.display = display;
        settings.levels_chosen = true;
        self.keep(settings);
    }

    /// Remembers `settings`, and writes them once they stop changing.
    fn keep(&self, settings: Settings) {
        if self.settings.replace(settings) == settings {
            return;
        }
        self.save_pending.set(true);
    }

    /// Writes the settings if they have changed since they were last
    /// written.
    fn save_now(&self) {
        // The log of signals seen only writes when it has something new.
        if let Err(reason) = self.seen.borrow_mut().save() {
            eprintln!("hugin-gtk: cannot save the log of signals seen: {reason}");
        }
        if !self.save_pending.replace(false) {
            return;
        }
        if let Err(reason) = self.settings.get().save(&self.settings_path) {
            eprintln!(
                "hugin-gtk: cannot save {}: {reason}",
                self.settings_path.display()
            );
        }
    }

    /// Looks at the sound card once a second, so that the status line
    /// tells when it fails or the sound breaks up, and at the clock, for
    /// what the band plan shows.
    fn watch_audio(self: &Rc<Self>) {
        glib::timeout_add_seconds_local(
            1,
            glib::clone!(
                #[weak(rename_to = window)]
                self,
                #[upgrade_or]
                glib::ControlFlow::Break,
                move || {
                    if window.session.check_audio() {
                        window.show_status();
                    }
                    window.keep_plan_current();
                    glib::ControlFlow::Continue
                }
            ),
        );
    }

    /// Writes changed settings every now and then, so that a drag of a
    /// scale is one write and a crash loses little.
    fn save_periodically(self: &Rc<Self>) {
        glib::timeout_add_local(
            SAVE_DELAY,
            glib::clone!(
                #[weak(rename_to = window)]
                self,
                #[upgrade_or]
                glib::ControlFlow::Break,
                move || {
                    window.save_now();
                    glib::ControlFlow::Continue
                }
            ),
        );
    }
}
