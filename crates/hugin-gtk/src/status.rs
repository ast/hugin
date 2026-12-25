use crate::format::format_hz;
use crate::notice::NoticeText;

/// The receiver as the status line describes it.
#[derive(Debug, Clone, PartialEq)]
pub struct ReceiverStatus {
    pub label: String,
    pub center_hz: f64,
    pub sample_rate: f64,
    pub streaming: bool,
}

/// What the status line has to tell.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Status {
    /// A problem that stops the program from working.
    pub fault: String,
    /// Why the engine is being waited for, when it is: it has not
    /// answered yet, or it was lost. Passes by itself.
    pub waiting: String,
    /// The engine's refusal of the last command.
    pub refusal: String,
    pub receiver: Option<ReceiverStatus>,
    /// The band the channel is tuned in, in words; empty for none.
    pub band: String,
    /// The channel listened to lies outside the receiver's band.
    pub out_of_band: bool,
    /// This client's key may listen at the engine but not command it.
    pub listen_only: bool,
    /// Sound was wanted, but there is no sound card to play it on.
    pub no_audio_output: bool,
    /// What the sound card reported as having gone wrong.
    pub audio_error: String,
    /// Times the sound has broken up, if it did so lately.
    pub audio_dropouts: u64,
    /// What the program is doing beside receiving, or has just done:
    /// fetching data, that it was fetched.
    pub activity: String,
    /// Why data from elsewhere was not fetched, if it was just tried.
    pub data_problem: String,
}

/// Said after why the engine is waited for.
const TRYING: &str = "Trying again…";

/// How much what the status line says matters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    /// As it should be.
    Normal,
    /// Works, but not as wanted.
    Caution,
    /// Does not work.
    Fault,
}

impl Status {
    /// What the line says first, and how much it matters: a problem that
    /// stops the program if there is one, else what the receiver is doing.
    pub fn message(&self) -> (Severity, String) {
        if !self.fault.is_empty() {
            return (Severity::Fault, self.fault.clone());
        }
        if !self.waiting.is_empty() {
            return (Severity::Caution, format!("{}. {TRYING}", self.waiting));
        }
        if !self.refusal.is_empty() {
            return (
                Severity::Fault,
                format!("The engine refused: {}", self.refusal),
            );
        }
        let Some(receiver) = &self.receiver else {
            return (Severity::Caution, "No receiver is open".to_string());
        };
        let mut text = format!(
            "{}  ·  centre {}  ·  {} kS/s  ·  {}",
            receiver.label,
            format_hz(receiver.center_hz, 1000.0),
            receiver.sample_rate / 1e3,
            if receiver.streaming {
                "streaming"
            } else {
                "stopped"
            },
        );
        if !self.band.is_empty() {
            text.push_str(&format!("  ·  in {}", self.band));
        }
        (Severity::Normal, text)
    }

    /// What is said over the display when there is no spectrum to show
    /// there: the fault, or that no receiver is open. `None` when the
    /// display has its spectrum.
    pub fn notice(&self) -> Option<NoticeText> {
        if !self.fault.is_empty() {
            // "What is wrong: why" reads better as two lines.
            let (title, detail) = self
                .fault
                .split_once(": ")
                .unwrap_or((self.fault.as_str(), ""));
            return Some(NoticeText {
                title: title.to_string(),
                detail: detail.to_string(),
            });
        }
        if !self.waiting.is_empty() {
            let (title, detail) = self
                .waiting
                .split_once(": ")
                .unwrap_or((self.waiting.as_str(), ""));
            return Some(NoticeText {
                title: title.to_string(),
                detail: if detail.is_empty() {
                    TRYING.to_string()
                } else {
                    format!("{detail}. {TRYING}")
                },
            });
        }
        if self.receiver.is_none() {
            return Some(NoticeText {
                title: "No receiver is open".to_string(),
                detail: "Open one with “hugin-ctl open sim” and “hugin-ctl start”, \
                         or start the engine with --device."
                    .to_string(),
            });
        }
        None
    }

    /// What is not as wanted though the program works, for the end of
    /// the line; empty when all is well or when there is a fault to show.
    pub fn cautions(&self) -> String {
        if self.message().0 != Severity::Normal {
            return String::new();
        }
        let mut cautions = Vec::new();
        if self.listen_only {
            cautions.push("listening only: this engine takes no commands from here".to_string());
        }
        if self.out_of_band {
            cautions.push("the channel is outside the receiver's band".to_string());
        }
        if self.no_audio_output {
            cautions.push("no audio output".to_string());
        }
        if !self.audio_error.is_empty() {
            cautions.push(format!("sound card: {}", self.audio_error));
        } else if self.audio_dropouts == 1 {
            cautions.push("1 audio dropout".to_string());
        } else if self.audio_dropouts > 1 {
            cautions.push(format!("{} audio dropouts", self.audio_dropouts));
        }
        if !self.data_problem.is_empty() {
            cautions.push(self.data_problem.clone());
        }
        cautions.join("  ·  ")
    }

    /// What is being done beside receiving, for the end of the line;
    /// empty when there is a fault to show instead.
    pub fn activity(&self) -> &str {
        if self.message().0 == Severity::Normal {
            &self.activity
        } else {
            ""
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_client_that_may_only_listen_is_told_so() {
        let status = Status {
            receiver: Some(ReceiverStatus {
                label: "Simulator".into(),
                center_hz: 7.1e6,
                sample_rate: 768e3,
                streaming: true,
            }),
            listen_only: true,
            ..Status::default()
        };
        assert!(status.cautions().starts_with("listening only"));
    }

    #[test]
    fn a_fetch_is_told_of_beside_what_is_received() {
        let receiving = Status {
            receiver: Some(ReceiverStatus {
                label: "Simulator".into(),
                center_hz: 7.1e6,
                sample_rate: 768e3,
                streaming: true,
            }),
            activity: "Fetching broadcast schedules…".into(),
            data_problem: "space weather not fetched: no route".into(),
            ..Status::default()
        };
        assert_eq!(receiving.activity(), "Fetching broadcast schedules…");
        assert_eq!(receiving.cautions(), "space weather not fetched: no route");
        // What is being done is no caution, and a fault is told alone.
        assert!(!receiving.cautions().contains("Fetching"));
        let broken = Status {
            fault: "The engine is gone".into(),
            ..receiving
        };
        assert_eq!(broken.activity(), "");
        assert_eq!(broken.cautions(), "");
    }

    #[test]
    fn the_most_serious_thing_is_shown() {
        let mut status = Status::default();
        assert_eq!(
            status.message(),
            (Severity::Caution, "No receiver is open".to_string())
        );
        status.receiver = Some(ReceiverStatus {
            label: "Simulator".into(),
            center_hz: 7_100_000.0,
            sample_rate: 768_000.0,
            streaming: true,
        });
        status.no_audio_output = true;
        assert_eq!(
            status.message(),
            (
                Severity::Normal,
                "Simulator  ·  centre 7.100 MHz  ·  768 kS/s  ·  streaming".to_string()
            )
        );
        assert_eq!(status.cautions(), "no audio output");
        status.no_audio_output = false;
        status.band = "40 m, CW".into();
        assert!(status.message().1.ends_with("streaming  ·  in 40 m, CW"));
        assert_eq!(status.cautions(), "");
        status.audio_dropouts = 3;
        status.out_of_band = true;
        assert_eq!(
            status.cautions(),
            "the channel is outside the receiver's band  ·  3 audio dropouts"
        );
        status.audio_error = "the device is gone".into();
        assert!(
            status
                .cautions()
                .ends_with("sound card: the device is gone")
        );
        assert_eq!(status.notice(), None);
        // A fault is all there is to say.
        status.refusal = "no such channel".into();
        assert_eq!(
            status.message(),
            (
                Severity::Fault,
                "The engine refused: no such channel".to_string()
            )
        );
        assert_eq!(status.cautions(), "");
        status.fault = "Not connected to the engine: no such socket".into();
        assert_eq!(
            status.message(),
            (
                Severity::Fault,
                "Not connected to the engine: no such socket".to_string()
            )
        );
        let notice = status.notice().unwrap();
        assert_eq!(notice.title, "Not connected to the engine");
        assert_eq!(notice.detail, "no such socket");
        // Without a receiver there is nothing to show, and that is said.
        let idle = Status::default();
        assert_eq!(idle.notice().unwrap().title, "No receiver is open");
    }

    #[test]
    fn a_lost_engine_is_waited_for_and_is_no_fault() {
        let status = Status {
            waiting: "Lost the engine: timed out".into(),
            ..Status::default()
        };
        assert_eq!(
            status.message(),
            (
                Severity::Caution,
                "Lost the engine: timed out. Trying again…".to_string()
            )
        );
        let notice = status.notice().unwrap();
        assert_eq!(notice.title, "Lost the engine");
        assert_eq!(notice.detail, "timed out. Trying again…");
        // A fault, which no waiting mends, is said instead.
        let status = Status {
            fault: "Not connected to the engine: its key has changed".into(),
            ..status
        };
        assert_eq!(status.message().0, Severity::Fault);
    }
}
