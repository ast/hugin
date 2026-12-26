//! The question the window asks about an engine met for the first time.

use super::Window;
use gtk::prelude::*;

/// A question that is up: whether the engine with this key is the one
/// meant.
pub(super) struct EngineQuestion {
    fingerprint: String,
    /// Takes the question off the screen when it is answered elsewhere.
    shown: gtk::gio::Cancellable,
}

impl Window {
    /// Asks whether an engine met for the first time is the one meant.
    /// "Trust" is the action `engine-trust`, which a script may send as
    /// well, and which only takes the fingerprint the question shows: an
    /// answer to an older question changes nothing.
    pub(super) fn ask_about_engine(&self, engine: &str, fingerprint: &str) {
        self.question_settled();
        let shown = gtk::gio::Cancellable::new();
        self.question.replace(Some(EngineQuestion {
            fingerprint: fingerprint.to_string(),
            shown: shown.clone(),
        }));
        let dialog = gtk::AlertDialog::builder()
            .modal(true)
            .message(format!("Trust the engine {engine}?"))
            .detail(format!(
                "It has not been met before. Its key has the fingerprint\n\n{fingerprint}\n\n\
                 Trust it only if that is the fingerprint the engine gives of itself: \
                 in its log when it starts, or with “hugin-ctl key show --file” on its \
                 machine. From then on only the engine with this key is taken for it."
            ))
            .buttons(["Cancel", "Trust"])
            .cancel_button(0)
            .default_button(0)
            .build();
        let parent = self.view.root().and_downcast::<gtk::Window>();
        let app = self.app.clone();
        let answer = fingerprint.to_variant();
        dialog.choose(parent.as_ref(), Some(&shown), move |choice| {
            if choice == Ok(1) {
                app.activate_action("engine-trust", Some(&answer));
            }
        });
    }

    /// Whether the question that is up shows this fingerprint.
    pub(super) fn question_is_about(&self, fingerprint: &str) -> bool {
        self.question
            .borrow()
            .as_ref()
            .is_some_and(|question| question.fingerprint == fingerprint.trim())
    }

    /// The question about an engine, if one is up, is no longer one:
    /// it was answered, or another engine was asked for.
    pub(super) fn question_settled(&self) {
        if let Some(question) = self.question.take() {
            question.shown.cancel();
        }
    }
}
