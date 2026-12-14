use crate::known_signal::width_words;
use crate::{Candidate, KnownSignal};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// How near a listed frequency a signal must be to count as being on it:
/// this much, or its own width if that is more. In Hz.
const ON_FREQUENCY_HZ: f64 = 3000.0;

/// A measured width fits a listed one from this much narrower to this
/// much wider: what a spectrum shows of a signal depends on how strong it
/// is and what it is sending.
const WIDTH_SLACK: f64 = 1.6;

/// The kinds of signal that are known.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Catalog {
    pub signals: Vec<KnownSignal>,
}

impl Catalog {
    /// The kinds of signal in one answer of the wiki's `ask` API, and
    /// where the next answer begins, if there are more.
    pub fn from_ask(json: &str) -> Result<(Vec<KnownSignal>, Option<u64>), String> {
        let answer: Value = serde_json::from_str(json).map_err(|err| format!("not JSON: {err}"))?;
        if let Some(problem) = answer["error"]["info"].as_str() {
            return Err(problem.to_string());
        }
        let results = &answer["query"]["results"];
        // No results at all come as an empty list, results as an object.
        let Some(results) = results.as_object() else {
            return match results.as_array() {
                Some(none) if none.is_empty() => Ok((Vec::new(), None)),
                _ => Err("no results in the answer".to_string()),
            };
        };
        let numbers = |value: &Value| -> Vec<f64> {
            value
                .as_array()
                .map(|list| {
                    list.iter()
                        .filter_map(Value::as_f64)
                        .filter(|number| number.is_finite() && *number > 0.0)
                        .collect()
                })
                .unwrap_or_default()
        };
        let words = |value: &Value| -> Vec<String> {
            value
                .as_array()
                .map(|list| {
                    list.iter()
                        .filter_map(Value::as_str)
                        .map(|word| word.trim().to_string())
                        .filter(|word| !word.is_empty())
                        .collect()
                })
                .unwrap_or_default()
        };
        let signals = results
            .iter()
            .map(|(name, result)| {
                let printed = &result["printouts"];
                KnownSignal {
                    name: name.clone(),
                    url: result["fullurl"].as_str().unwrap_or_default().to_string(),
                    freqs_hz: numbers(&printed["Frequencies"]),
                    bandwidths_hz: numbers(&printed["Bandwidth"]),
                    modes: words(&printed["Mode"]),
                    modulations: words(&printed["Modulation"]),
                    locations: words(&printed["Location"]),
                }
            })
            .collect();
        Ok((signals, answer["query-continue-offset"].as_u64()))
    }

    /// The kinds of signal that one found at `freq_hz`, `width_hz` wide
    /// if its width was measured, may be: the best fits first, `most` at
    /// most.
    ///
    /// A kind is a candidate if the frequency is one it is listed at or
    /// within the range it is listed over, and its width, where both are
    /// known, is not far off. Being on a listed frequency counts for more
    /// than being somewhere in a wide range, and a width that fits for
    /// more than one that is not known.
    pub fn identify(&self, freq_hz: f64, width_hz: Option<f64>, most: usize) -> Vec<Candidate<'_>> {
        let mut candidates: Vec<Candidate> = self
            .signals
            .iter()
            .filter_map(|signal| {
                let (place, place_why) = place_fit(signal, freq_hz, width_hz)?;
                let (width, width_why) = width_fit(signal, width_hz)?;
                Some(Candidate {
                    signal,
                    score: place * width,
                    why: match width_why {
                        Some(width_why) => format!("{place_why}, {width_why}"),
                        None => place_why,
                    },
                })
            })
            .collect();
        candidates.sort_by(|a, b| {
            b.score
                .total_cmp(&a.score)
                .then_with(|| a.signal.name.cmp(&b.signal.name))
        });
        candidates.truncate(most);
        candidates
    }
}

/// How well a frequency fits where a kind of signal is listed, and why;
/// `None` if it does not fit at all.
fn place_fit(signal: &KnownSignal, freq_hz: f64, width_hz: Option<f64>) -> Option<(f32, String)> {
    let near = ON_FREQUENCY_HZ.max(width_hz.unwrap_or(0.0));
    if signal
        .freqs_hz
        .iter()
        .any(|listed| (listed - freq_hz).abs() <= near)
    {
        return Some((1.0, "on a frequency it is listed at".to_string()));
    }
    let (lo, hi) = signal.freq_range()?;
    if !(lo..=hi).contains(&freq_hz) {
        return None;
    }
    // Somewhere in a range says the less the wider the range is: a kind
    // listed over all of shortwave is everywhere.
    let octaves = (hi / lo).log2() as f32;
    Some((
        (0.7 - 0.1 * octaves).max(0.3),
        format!(
            "within {:.3} to {:.3} MHz, where it is listed",
            lo / 1e6,
            hi / 1e6
        ),
    ))
}

/// How well a measured width fits those a kind of signal is listed with,
/// and why; `None` if it is far off.
fn width_fit(signal: &KnownSignal, width_hz: Option<f64>) -> Option<(f32, Option<String>)> {
    let (Some(width_hz), Some((lo, hi))) = (width_hz.filter(|w| *w > 0.0), signal.width_range())
    else {
        // Nothing to compare: neither for nor against.
        return Some((0.5, None));
    };
    if width_hz < lo / WIDTH_SLACK || width_hz > hi * WIDTH_SLACK {
        return None;
    }
    // Best on a listed width, less the further from the nearest one.
    let off = signal
        .bandwidths_hz
        .iter()
        .map(|listed| (width_hz / listed).log2().abs())
        .fold(f64::INFINITY, f64::min);
    let fit = (1.0 - 0.4 * off / WIDTH_SLACK.log2()).clamp(0.6, 1.0) as f32;
    Some((
        fit,
        Some(format!("about as wide ({})", width_words(width_hz))),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An answer as the wiki gives it.
    const ANSWER: &str = r#"{"query-continue-offset": 500, "query": {"printrequests": [], "results": {
        "FT8": {"printouts": {"Frequencies": [7074000, 14074000], "Bandwidth": [50],
            "Mode": ["USB"], "Modulation": ["FSK"], "Location": ["Worldwide"], "Description": []},
            "fulltext": "FT8", "fullurl": "https://www.sigidwiki.com/wiki/FT8", "namespace": 0},
        "STANAG 4285": {"printouts": {"Frequencies": [3000000, 30000000], "Bandwidth": [2750],
            "Mode": ["USB"], "Modulation": ["PSK"], "Location": [], "Description": []},
            "fulltext": "STANAG 4285", "fullurl": "https://www.sigidwiki.com/wiki/STANAG_4285"},
        "'OTH-SW' OTH Radar": {"printouts": {"Frequencies": [6000000, 30000000],
            "Bandwidth": [40000, 60000, 80000], "Mode": ["USB"], "Modulation": ["FMCW"],
            "Location": ["China"], "Description": []},
            "fulltext": "'OTH-SW' OTH Radar", "fullurl": "https://www.sigidwiki.com/wiki/OTH"},
        "Mystery": {"printouts": {"Frequencies": [7000000, 7200000], "Bandwidth": [],
            "Mode": [], "Modulation": [], "Location": [""], "Description": []},
            "fulltext": "Mystery", "fullurl": "https://www.sigidwiki.com/wiki/Mystery"},
        "Elsewhere": {"printouts": {"Frequencies": [433920000], "Bandwidth": [3000],
            "Mode": ["NFM"], "Modulation": ["FSK"], "Location": [], "Description": []},
            "fulltext": "Elsewhere", "fullurl": "https://www.sigidwiki.com/wiki/Elsewhere"}
    }, "serializer": "SMW", "version": 0.5, "meta": {"count": 5, "offset": 0}}}"#;

    fn catalog() -> Catalog {
        let (signals, next) = Catalog::from_ask(ANSWER).unwrap();
        assert_eq!(next, Some(500));
        Catalog { signals }
    }

    #[test]
    fn an_answer_of_the_wiki_is_read() {
        let catalog = catalog();
        assert_eq!(catalog.signals.len(), 5);
        let ft8 = catalog.signals.iter().find(|s| s.name == "FT8").unwrap();
        assert_eq!(ft8.freqs_hz, [7_074_000.0, 14_074_000.0]);
        assert_eq!(ft8.url, "https://www.sigidwiki.com/wiki/FT8");
        assert_eq!(ft8.summary(), "FSK · USB · 50 Hz wide");
        let radar = &catalog.signals[0];
        assert_eq!(radar.summary(), "FMCW · USB · 40 kHz to 80 kHz wide");
        // Empty words are no words.
        let mystery = catalog
            .signals
            .iter()
            .find(|s| s.name == "Mystery")
            .unwrap();
        assert!(mystery.locations.is_empty());
        assert_eq!(mystery.summary(), "");

        // The last page, an empty answer, an error and nonsense.
        let last = r#"{"query": {"results": {"A": {"printouts": {}, "fullurl": "u"}}}}"#;
        assert_eq!(Catalog::from_ask(last).unwrap().1, None);
        assert_eq!(
            Catalog::from_ask(r#"{"query": {"results": []}}"#).unwrap(),
            (Vec::new(), None)
        );
        let refused = r#"{"error": {"code": "x", "info": "too many requests"}}"#;
        assert_eq!(Catalog::from_ask(refused).unwrap_err(), "too many requests");
        assert!(Catalog::from_ask("<html>").is_err());
        assert!(Catalog::from_ask("{}").is_err());
    }

    #[test]
    fn a_signal_is_matched_by_where_it_is_and_how_wide() {
        let catalog = catalog();
        let names = |freq_hz: f64, width_hz: Option<f64>| -> Vec<&str> {
            catalog
                .identify(freq_hz, width_hz, 10)
                .iter()
                .map(|candidate| candidate.signal.name.as_str())
                .collect()
        };
        // Narrow, on FT8's frequency: FT8 first; the wide ones are out,
        // the one of unknown width stays in, behind.
        assert_eq!(names(7_074_500.0, Some(60.0)), ["FT8", "Mystery"]);
        // Three kilohertz wide at the same place: not FT8.
        assert_eq!(
            names(7_074_500.0, Some(2_900.0)),
            ["STANAG 4285", "Mystery"]
        );
        // A radar's width, anywhere in its range.
        assert_eq!(names(12_000_000.0, Some(55_000.0)), ["'OTH-SW' OTH Radar"]);
        // Width not measured: all that are listed there, the one on its
        // frequency first.
        assert_eq!(names(14_074_000.0, None)[0], "FT8");
        assert_eq!(names(14_074_000.0, None).len(), 3);
        // Nothing is listed on long wave.
        assert!(names(200_000.0, Some(3_000.0)).is_empty());
        assert_eq!(catalog.identify(14_074_000.0, None, 1).len(), 1);
    }

    #[test]
    fn why_a_candidate_fits_is_said() {
        let catalog = catalog();
        let exact = &catalog.identify(7_074_000.0, Some(50.0), 1)[0];
        assert_eq!(
            exact.why,
            "on a frequency it is listed at, about as wide (50 Hz)"
        );
        assert!(exact.score > 0.9);
        let ranged = &catalog.identify(9_000_000.0, Some(2_750.0), 1)[0];
        assert_eq!(
            ranged.why,
            "within 3.000 to 30.000 MHz, where it is listed, about as wide (2.8 kHz)"
        );
        assert!(ranged.score < exact.score);
        let unmeasured = &catalog.identify(7_100_000.0, None, 9);
        assert!(unmeasured.iter().all(|c| !c.why.contains("wide")));
    }

    #[test]
    fn the_catalogue_is_kept_as_it_was_read() {
        let catalog = catalog();
        let text = serde_json::to_string(&catalog).unwrap();
        assert_eq!(serde_json::from_str::<Catalog>(&text).unwrap(), catalog);
    }
}
