use crate::format::format_hz;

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
    /// The engine's refusal of the last command.
    pub refusal: String,
    pub receiver: Option<ReceiverStatus>,
    /// The band the channel is tuned in, in words; empty for none.
    pub band: String,
    /// The channel listened to lies outside the receiver's band.
    pub out_of_band: bool,
    /// Sound was wanted, but there is no sound card to play it on.
    pub no_audio_output: bool,
    /// What the sound card reported as having gone wrong.
    pub audio_error: String,
    /// Times the sound has broken up, if it did so lately.
    pub audio_dropouts: u64,
}

impl Status {
    /// The one line to show: the most serious thing there is to say.
    pub fn text(&self) -> String {
        if !self.fault.is_empty() {
            return self.fault.clone();
        }
        if !self.refusal.is_empty() {
            return format!("The engine refused: {}", self.refusal);
        }
        let Some(receiver) = &self.receiver else {
            return "No receiver is open. Start one with: hugin-ctl open sim && hugin-ctl start"
                .to_string();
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
        if self.out_of_band {
            text.push_str("  ·  the channel is outside the receiver's band");
        }
        if self.no_audio_output {
            text.push_str("  ·  no audio output");
        }
        if !self.audio_error.is_empty() {
            text.push_str(&format!("  ·  sound card: {}", self.audio_error));
        } else if self.audio_dropouts == 1 {
            text.push_str("  ·  1 audio dropout");
        } else if self.audio_dropouts > 1 {
            text.push_str(&format!("  ·  {} audio dropouts", self.audio_dropouts));
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_most_serious_thing_is_shown() {
        let mut status = Status::default();
        assert!(status.text().starts_with("No receiver is open"));
        status.receiver = Some(ReceiverStatus {
            label: "Simulator".into(),
            center_hz: 7_100_000.0,
            sample_rate: 768_000.0,
            streaming: true,
        });
        status.no_audio_output = true;
        assert_eq!(
            status.text(),
            "Simulator  ·  centre 7.100 MHz  ·  768 kS/s  ·  streaming  ·  no audio output"
        );
        status.no_audio_output = false;
        status.band = "40 m, CW".into();
        assert!(status.text().ends_with("streaming  ·  in 40 m, CW"));
        status.band.clear();
        status.audio_dropouts = 3;
        assert!(status.text().ends_with("streaming  ·  3 audio dropouts"));
        status.audio_error = "the device is gone".into();
        assert!(
            status
                .text()
                .ends_with("streaming  ·  sound card: the device is gone")
        );
        status.refusal = "no such channel".into();
        assert_eq!(status.text(), "The engine refused: no such channel");
        status.fault = "Not connected".into();
        assert_eq!(status.text(), "Not connected");
    }
}
