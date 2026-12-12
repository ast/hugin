/// Rise and fall time of the keying envelope in seconds; hard keying would
/// splatter key clicks across the band.
const RAMP_S: f64 = 0.005;

/// On-off keying envelope for a repeating Morse message.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Keying {
    /// One entry per Morse unit: key down or up.
    units: Vec<bool>,
    unit_s: f64,
}

impl Keying {
    /// Characters without a Morse code are skipped.
    pub(crate) fn new(text: &str, wpm: f64) -> Keying {
        let mut units = Vec::new();
        for word in text.split_whitespace() {
            for ch in word.chars() {
                let Some(code) = morse(ch) else { continue };
                for element in code.chars() {
                    let on = if element == '-' { 3 } else { 1 };
                    units.extend(std::iter::repeat_n(true, on));
                    units.push(false);
                }
                // Three units between letters, one of which is already there.
                units.extend([false, false]);
            }
            // Seven units between words, three of which are already there.
            units.extend([false; 4]);
        }
        if units.is_empty() {
            units.push(false);
        }
        // The standard word PARIS is 50 units long.
        Keying {
            units,
            unit_s: 1.2 / wpm.max(1.0),
        }
    }

    /// Envelope amplitude, 0..=1, at `t` seconds.
    pub(crate) fn envelope(&self, t: f64) -> f64 {
        let position = t / self.unit_s;
        let index = position.floor() as usize % self.units.len();
        if !self.units[index] {
            return 0.0;
        }
        let ramp = RAMP_S.min(self.unit_s / 2.0);
        let into_unit = position.fract() * self.unit_s;
        let left_in_unit = self.unit_s - into_unit;
        let previous = self.units[(index + self.units.len() - 1) % self.units.len()];
        let next = self.units[(index + 1) % self.units.len()];

        let shape = |x: f64| (std::f64::consts::FRAC_PI_2 * x).sin().powi(2);
        if !previous && into_unit < ramp {
            shape(into_unit / ramp)
        } else if !next && left_in_unit < ramp {
            shape(left_in_unit / ramp)
        } else {
            1.0
        }
    }

    /// Length of one repetition of the message in seconds.
    #[cfg(test)]
    pub(crate) fn period_s(&self) -> f64 {
        self.units.len() as f64 * self.unit_s
    }
}

fn morse(ch: char) -> Option<&'static str> {
    Some(match ch.to_ascii_uppercase() {
        'A' => ".-",
        'B' => "-...",
        'C' => "-.-.",
        'D' => "-..",
        'E' => ".",
        'F' => "..-.",
        'G' => "--.",
        'H' => "....",
        'I' => "..",
        'J' => ".---",
        'K' => "-.-",
        'L' => ".-..",
        'M' => "--",
        'N' => "-.",
        'O' => "---",
        'P' => ".--.",
        'Q' => "--.-",
        'R' => ".-.",
        'S' => "...",
        'T' => "-",
        'U' => "..-",
        'V' => "...-",
        'W' => ".--",
        'X' => "-..-",
        'Y' => "-.--",
        'Z' => "--..",
        '0' => "-----",
        '1' => ".----",
        '2' => "..---",
        '3' => "...--",
        '4' => "....-",
        '5' => ".....",
        '6' => "-....",
        '7' => "--...",
        '8' => "---..",
        '9' => "----.",
        '/' => "-..-.",
        '?' => "..--..",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paris_is_fifty_units() {
        let keying = Keying::new("PARIS", 20.0);
        assert_eq!(keying.units.len(), 50);
        assert!((keying.period_s() - 3.0).abs() < 1e-9);
    }

    #[test]
    fn letter_and_word_spacing() {
        // E is one dit, T is one dah.
        let keying = Keying::new("ET E", 20.0);
        let expected = [
            true, false, false, false, // E and the letter gap
            true, true, true, false, false, false, false, false, false,
            false, // T and the word gap
            true, false, false, false, false, false, false, false, // E and the word gap
        ];
        assert_eq!(keying.units, expected);
    }

    #[test]
    fn envelope_is_shaped() {
        let keying = Keying::new("T", 20.0);
        let unit = 0.06;
        assert_eq!(keying.envelope(0.0), 0.0);
        assert!(keying.envelope(0.0025) > 0.4 && keying.envelope(0.0025) < 0.6);
        assert_eq!(keying.envelope(unit * 1.5), 1.0);
        assert!(keying.envelope(unit * 3.0 - 0.0025) < 0.6);
        assert_eq!(keying.envelope(unit * 3.5), 0.0);
        // Repeats.
        assert_eq!(keying.envelope(keying.period_s() + unit * 1.5), 1.0);
    }

    #[test]
    fn unknown_characters_are_skipped() {
        assert_eq!(Keying::new("E", 20.0), Keying::new("#E!", 20.0));
        assert_eq!(Keying::new("", 20.0).envelope(0.5), 0.0);
    }
}
