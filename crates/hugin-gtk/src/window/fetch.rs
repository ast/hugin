//! Fetching in the background: the broadcast schedules and the space
//! weather. The program works without either; a failure is said where
//! the data would have been shown.

use super::Window;
use crate::data_note::DataNote;
use hugin_bandplan::UtcTime;
use hugin_data::{EibiCache, Fetched, SwpcCache};
use hugin_prop::SpaceWeather;
use std::cell::{Cell, Ref, RefCell};

/// Seconds from one try at a fetch to the next.
const RETRY_S: i64 = 600;

/// How a fetch in the background went.
pub(super) enum FetchOutcome {
    Schedules(Result<Fetched, String>),
    Weather(Result<SpaceWeather, String>),
}

/// How the fetching of one kind of data stands.
#[derive(Default)]
pub(super) struct Fetch {
    under_way: Cell<bool>,
    /// When a fetch was last begun.
    tried_at: Cell<i64>,
    /// Why the last one failed; empty if it did not.
    problem: RefCell<String>,
}

impl Fetch {
    pub fn under_way(&self) -> bool {
        self.under_way.get()
    }

    fn problem(&self) -> Ref<'_, String> {
        self.problem.borrow()
    }

    /// Whether a fetch is to begin now, which is then taken as begun:
    /// not while one is under way, and unless `anyway` neither when what
    /// is at hand is fresh nor right after another try.
    fn begin(&self, now: i64, anyway: bool, fresh: impl FnOnce() -> bool) -> bool {
        let too_soon = now - self.tried_at.get() < RETRY_S;
        if self.under_way.get() || (!anyway && (too_soon || fresh())) {
            return false;
        }
        self.under_way.set(true);
        self.tried_at.set(now);
        true
    }

    fn finished<T>(&self, outcome: &Result<T, String>) {
        self.under_way.set(false);
        self.problem
            .replace(outcome.as_ref().err().cloned().unwrap_or_default());
    }
}

impl Window {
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
    pub(super) fn why_no_weather(&self) -> String {
        let problem = self.space_weather.problem();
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
    pub(super) fn schedules_note(&self) -> String {
        let cache = EibiCache::new(&hugin_bandplan::cache_dir(), UtcTime::now());
        let problem = self.schedules.problem();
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

    /// Whether a fetch of one kind is to begin now (see `Fetch::begin`).
    /// Never when started with `--offline`, which is said if the fetch
    /// was asked for.
    fn begins(&self, fetch: &Fetch, anyway: bool, fresh: impl FnOnce() -> bool) -> bool {
        let now = UtcTime::now().0;
        if self.args.offline {
            if anyway {
                self.note_data(DataNote::failed(
                    "started with --offline: nothing is fetched".to_string(),
                    now,
                ));
            }
            return false;
        }
        let begins = fetch.begin(now, anyway, fresh);
        if begins {
            self.show_status();
        }
        begins
    }

    /// Fetches the space weather in the background, if what is at hand
    /// is missing or more than half an hour old, or `anyway`.
    pub(super) fn fetch_weather(&self, anyway: bool) {
        let cache = SwpcCache::new(&hugin_bandplan::cache_dir());
        if self.begins(&self.space_weather, anyway, || cache.is_fresh()) {
            let report = self.fetched.clone();
            std::thread::spawn(move || {
                let _ = report.send_blocking(FetchOutcome::Weather(cache.update()));
            });
        }
    }

    /// Fetches the season's broadcast schedules in the background, if
    /// those at hand are missing or old, or `anyway`.
    pub(super) fn fetch_schedules(&self, anyway: bool) {
        let cache = EibiCache::new(&hugin_bandplan::cache_dir(), UtcTime::now());
        if self.begins(&self.schedules, anyway, || cache.is_fresh()) {
            let report = self.fetched.clone();
            std::thread::spawn(move || {
                let _ = report.send_blocking(FetchOutcome::Schedules(cache.update()));
            });
        }
    }

    /// Has the status line say how a fetch went, for a while.
    fn note_data(&self, note: DataNote) {
        self.data_note.replace(Some(note));
        self.show_status();
    }

    /// Stops saying how a fetch went when it has been said long enough.
    pub(super) fn forget_old_data_note(&self) {
        let now = UtcTime::now().0;
        let over = self
            .data_note
            .borrow()
            .as_ref()
            .is_some_and(|note| note.is_over(now));
        if over {
            self.data_note.replace(None);
            self.show_status();
        }
    }

    /// Takes in how a fetch went: says so in the status line, `done` if
    /// it went well, and remembers why if it did not.
    fn fetch_finished<T>(
        &self,
        fetch: &Fetch,
        what: &str,
        outcome: &Result<T, String>,
        done: impl FnOnce(&T) -> String,
    ) {
        let now = UtcTime::now().0;
        fetch.finished(outcome);
        self.note_data(match outcome {
            Ok(fetched) => DataNote::done(done(fetched), now),
            Err(reason) => {
                eprintln!("hugin-gtk: no new {what}: {reason}");
                DataNote::failed(format!("{what} not fetched: {reason}"), now)
            }
        });
    }

    pub(super) fn on_fetched(&self, outcome: FetchOutcome) {
        match outcome {
            FetchOutcome::Schedules(outcome) => {
                self.fetch_finished(
                    &self.schedules,
                    "broadcast schedules",
                    &outcome,
                    |fetched| {
                        format!(
                            "Broadcast schedules up to date ({} transmissions)",
                            fetched.stations
                        )
                    },
                );
                match outcome {
                    Ok(fetched) if fetched.changed => {
                        eprintln!(
                            "hugin-gtk: fetched the schedules of {} transmissions to {}",
                            fetched.stations,
                            fetched.path.display()
                        );
                        self.load_plan();
                    }
                    _ => self.show_plan(),
                }
            }
            FetchOutcome::Weather(outcome) => {
                self.fetch_finished(&self.space_weather, "space weather", &outcome, |_| {
                    "Space weather up to date".to_string()
                });
                if let Ok(weather) = outcome {
                    self.weather.set(Some((weather, UtcTime::now())));
                }
                self.show_conditions();
            }
        }
    }
}
