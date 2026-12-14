//! The EiBi schedules of shortwave broadcasts (www.eibispace.de), which
//! their author gives free to use, copy and distribute: one file a
//! season, of who is on which frequency at what time of day.
//!
//! This reads such a file into stations with schedules. Fetching it is
//! `hugin-data`'s business.

use crate::{Kind, Schedule, Station, UtcTime};

/// Where the schedules are published. The server's certificate does not
/// cover it over HTTPS.
const BASE_URL: &str = "http://www.eibispace.de/dx";

/// The season a moment is in, as EiBi names it: `a26` from the last
/// Sunday of March 2026, `b26` from the last Sunday of October 2026 until
/// the last Sunday of March 2027.
pub fn season(now: UtcTime) -> String {
    let (year, _, _) = now.date();
    // The last Sunday of a month with 31 days.
    let last_sunday = |year: i32, month: u8| {
        let last = UtcTime::from_date(year, month, 31, 0, 0);
        last.plus(-86_400 * ((last.weekday() as i64 + 1) % 7))
    };
    let (letter, year) = if now < last_sunday(year, 3) {
        ('b', year - 1)
    } else if now < last_sunday(year, 10) {
        ('a', year)
    } else {
        ('b', year)
    };
    format!("{letter}{:02}", year.rem_euclid(100))
}

/// The name of the schedule file of the season a moment is in.
pub fn file_name(now: UtcTime) -> String {
    format!("sked-{}.csv", season(now))
}

/// Where the schedule file of the season a moment is in is fetched from.
pub fn url(now: UtcTime) -> String {
    format!("{BASE_URL}/{}", file_name(now))
}

/// The text of a schedule file, which is in Windows-1252.
pub fn decode(bytes: &[u8]) -> String {
    // The printable part of Windows-1252 that Latin-1 does not have is of
    // no use in station names; the rest is the same as Unicode.
    bytes.iter().map(|&byte| byte as char).collect()
}

/// What the language codes most often seen stand for.
fn language(code: &str) -> &str {
    match code {
        "A" => "Arabic",
        "AM" => "Amharic",
        "CA" => "Cantonese",
        "D" => "German",
        "DR" => "Dari",
        "E" => "English",
        "F" => "French",
        "FS" => "Persian",
        "HA" => "Hausa",
        "HI" => "Hindi",
        "I" => "Italian",
        "J" => "Japanese",
        "K" => "Korean",
        "M" => "Mandarin",
        "MO" => "Mongolian",
        "NL" => "Dutch",
        "P" => "Portuguese",
        "PS" => "Pashto",
        "R" => "Russian",
        "S" => "Spanish",
        "TB" => "Tibetan",
        "UI" => "Uyghur",
        "VN" => "Vietnamese",
        other => other,
    }
}

/// The stations of a schedule file. Lines that make no sense are left
/// out; their number is the second value.
pub fn parse(text: &str) -> (Vec<Station>, usize) {
    let mut stations = Vec::new();
    let mut skipped = 0;
    for line in text.lines().skip(1) {
        if line.trim().is_empty() {
            continue;
        }
        match station(line) {
            Some(station) => stations.push(station),
            None => skipped += 1,
        }
    }
    (stations, skipped)
}

/// One line: kHz; time; days; country; station; language; target; site;
/// persistence; start; stop.
fn station(line: &str) -> Option<Station> {
    let mut fields = line.split(';').map(str::trim);
    let khz: f64 = fields.next()?.parse().ok()?;
    let time = fields.next()?;
    let days = fields.next()?;
    let country = fields.next()?;
    let name = fields.next()?;
    let language_code = fields.next().unwrap_or("");
    let target = fields.next().unwrap_or("");
    if !khz.is_finite() || khz <= 0.0 || name.is_empty() {
        return None;
    }
    let schedule = Schedule::parse(time, days)?;

    // Codes that begin with a dash are not languages but kinds of signal.
    let (kind, mode, what) = match language_code {
        "-CW" => (Kind::Utility, Some("cw"), "Morse"),
        "-TS" => (Kind::Time, None, "time signal"),
        "-TY" => (Kind::Utility, None, "teletype"),
        "-HF" => (Kind::Aero, Some("usb"), "HFDL"),
        "-MX" => (Kind::Broadcast, Some("am"), "music"),
        code if code.starts_with('-') => (Kind::Utility, None, &code[1..]),
        "" => (Kind::Utility, None, ""),
        _ => (Kind::Broadcast, Some("am"), ""),
    };
    let mut note: Vec<String> = Vec::new();
    if !what.is_empty() {
        note.push(what.to_string());
    } else if !language_code.is_empty() {
        // "D,E": in German and in English.
        let languages: Vec<&str> = language_code.split(',').map(language).collect();
        note.push(languages.join(" and "));
    }
    if !target.is_empty() {
        note.push(format!("to {target}"));
    }
    if !country.is_empty() {
        note.push(format!("from {country}"));
    }
    note.push(format!("{time} UTC"));
    if !days.is_empty() {
        note.push(days.to_string());
    }
    Some(Station {
        freq_hz: (khz * 1000.0).round(),
        name: name.to_string(),
        mode: mode.map(str::to_string),
        kind,
        note: note.join(", "),
        schedule: Some(schedule),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seasons_change_on_the_last_sundays_of_march_and_october() {
        let season_on = |year, month, day| season(UtcTime::from_date(year, month, day, 12, 0));
        assert_eq!(season_on(2026, 12, 14), "b26");
        assert_eq!(season_on(2027, 1, 10), "b26");
        // The last Sunday of March 2027 is the 28th.
        assert_eq!(season_on(2027, 3, 27), "b26");
        assert_eq!(season_on(2027, 3, 28), "a27");
        // The last Sunday of October 2026 is the 25th.
        assert_eq!(season_on(2026, 10, 24), "a26");
        assert_eq!(season_on(2026, 10, 25), "b26");
        let now = UtcTime::from_date(2026, 12, 14, 8, 0);
        assert_eq!(file_name(now), "sked-b26.csv");
        assert_eq!(url(now), "http://www.eibispace.de/dx/sked-b26.csv");
    }

    #[test]
    fn lines_become_stations_with_schedules() {
        let text = "kHz:75;Time(UTC):93;Days:59;ITU:49;Station:201;Lng:49;Target:62;Remarks:135;P:35;Start:60;Stop:60;\n\
            16.4;0000-2400;;NOR;JXN Noviken Sub comms;;NAO;no;1;;[0923]\n\
            18.1;0000-2400;;RUS;RDL Russian Navy;-CW;RUS;xx;1;;[1219]\n\
            12015;1500-1530;Mo-Fr;MNG;Voice of Mongolia;J;As;u;8;;\n\
            nonsense;1500-1530;;;;;;;;;\n\
            6000;15-16;;CUB;Radio Habana;S;;;;;\n";
        let (stations, skipped) = parse(text);
        assert_eq!(skipped, 2);
        assert_eq!(stations.len(), 3);
        assert_eq!(stations[0].freq_hz, 16_400.0);
        assert_eq!(stations[0].kind, Kind::Utility);
        assert_eq!(stations[1].mode.as_deref(), Some("cw"));
        let mongolia = &stations[2];
        assert_eq!(mongolia.freq_hz, 12_015_000.0);
        assert_eq!(mongolia.name, "Voice of Mongolia");
        assert_eq!(mongolia.kind, Kind::Broadcast);
        assert_eq!(mongolia.mode.as_deref(), Some("am"));
        assert_eq!(
            mongolia.note,
            "Japanese, to As, from MNG, 1500-1530 UTC, Mo-Fr"
        );
        // A Monday afternoon, and the Saturday after.
        let monday = UtcTime::from_date(2026, 12, 14, 15, 10);
        assert!(mongolia.on_air(monday));
        assert!(!mongolia.on_air(monday.plus(5 * 86_400)));
        assert!(!mongolia.on_air(monday.plus(3600)));
    }

    #[test]
    fn the_files_own_letters_are_read() {
        assert_eq!(decode(b"R\xe1dio Nacional"), "Rádio Nacional");
    }
}
