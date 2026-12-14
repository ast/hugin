//! Where the bands and the names of known frequencies go on the display.
//! Pure geometry: what is drawn from it is `BandOverlay`'s business.

use super::view::View;
use hugin_bandplan::{Kind, Plan, Station, UtcTime};

/// Bands that lie over one another are drawn in this many lanes, one above
/// the other; what still does not fit is left out.
pub const LANES: usize = 2;

/// Height of a lane of the band strip, in pixels.
pub const LANE_HEIGHT: f64 = 16.0;

/// Where the first row of labels begins, below the frequency scale and
/// the pointer's read-out.
pub const LABEL_TOP: f64 = 50.0;

/// Height of a row of labels, with the space under it.
pub const LABEL_ROW: f64 = 18.0;

/// Height of a label itself.
pub const LABEL_HEIGHT: f64 = 16.0;

/// Most rows of labels.
pub const LABEL_ROWS: usize = 3;

/// Space inside a label, left and right of its text.
pub const LABEL_PAD: f64 = 4.0;

/// Space kept between labels in a row.
const LABEL_GAP: f64 = 4.0;

/// Space between a label and the tick that marks its frequency.
const TICK_GAP: f64 = 3.0;

/// Space text needs around it inside a bar.
const BAR_PAD: f64 = 5.0;

/// Stations considered for labels at once; with more than this in view
/// the names would say nothing anyway.
const MAX_CANDIDATES: usize = 600;

/// A band as drawn: a bar in the strip.
#[derive(Debug, Clone, PartialEq)]
pub struct Bar {
    /// Left and right end in pixels, inside the display.
    pub x0: f64,
    pub x1: f64,
    pub lane: usize,
    pub kind: Kind,
    /// Names written in the bar, each with where it begins.
    pub texts: Vec<(f64, String)>,
    /// Where segments of the band meet.
    pub dividers: Vec<f64>,
}

/// The name of a station as drawn.
#[derive(Debug, Clone, PartialEq)]
pub struct Placed {
    /// Where its frequency is.
    pub tick: f64,
    /// Left end and width of the label.
    pub left: f64,
    pub width: f64,
    pub row: usize,
    pub station: Station,
}

impl Placed {
    /// Top of the label.
    pub fn top(&self) -> f64 {
        LABEL_TOP + self.row as f64 * LABEL_ROW
    }
}

/// Everything of the band plan that is drawn for a view.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Annotations {
    pub bars: Vec<Bar>,
    /// By frequency.
    pub labels: Vec<Placed>,
}

impl Annotations {
    /// The label at a place on the display.
    pub fn label_at(&self, x: f64, y: f64) -> Option<usize> {
        self.labels.iter().position(|label| {
            let top = label.top();
            (label.left..=label.left + label.width).contains(&x)
                && (top..=top + LABEL_HEIGHT).contains(&y)
        })
    }

    /// Height of the band strip.
    pub fn strip_height(&self) -> f64 {
        let lanes = self.bars.iter().map(|bar| bar.lane + 1).max().unwrap_or(0);
        lanes as f64 * LANE_HEIGHT
    }
}

/// Rows of labels there is room for in a plot `plot_height` high.
pub fn label_rows(plot_height: f64) -> usize {
    let room = plot_height - LABEL_TOP - LANES as f64 * LANE_HEIGHT;
    ((room / LABEL_ROW).floor().max(0.0) as usize).min(LABEL_ROWS)
}

/// Lays out what `plan` knows of the frequencies in `view` and has on
/// the air at `now`, on a display `width` pixels wide with room for
/// `rows` rows of labels. `measure` gives the width of a text in pixels.
pub fn lay_out(
    plan: &Plan,
    view: View,
    now: UtcTime,
    width: f64,
    (bands, labels): (bool, bool),
    rows: usize,
    measure: &mut dyn FnMut(&str) -> f64,
) -> Annotations {
    let mut annotations = Annotations::default();
    if width < 1.0 || view.span_hz <= 0.0 {
        return annotations;
    }
    if bands {
        annotations.bars = bars(plan, view, width, measure);
    }
    if labels && rows > 0 {
        let stations = plan.on_air(view.f_lo(), view.f_hi(), now);
        annotations.labels = place_labels(stations, view, width, rows, measure);
    }
    annotations
}

fn bars(plan: &Plan, view: View, width: f64, measure: &mut dyn FnMut(&str) -> f64) -> Vec<Bar> {
    let x_of = |freq_hz: f64| view.x_of(freq_hz) * width;
    let clip = |lo_hz: f64, hi_hz: f64| (x_of(lo_hz).max(0.0), x_of(hi_hz).min(width));
    let mut lane_ends = [f64::NEG_INFINITY; LANES];
    let mut bars = Vec::new();
    for band in plan.bands_in(view.f_lo(), view.f_hi()) {
        let (x0, x1) = clip(band.lo_hz, band.hi_hz);
        // A band narrower than a pixel is still there.
        let x1 = x1.max(x0 + 2.0);
        let Some(lane) = lane_ends.iter().position(|end| x0 >= end - 0.5) else {
            continue;
        };
        lane_ends[lane] = x1;

        // A name is centred in the part of its range that is in view, so
        // that it stays readable when zoomed inside it.
        let mut centred = |text: &str, (lo, hi): (f64, f64)| {
            let text_width = measure(text);
            (text_width + 2.0 * BAR_PAD <= hi - lo)
                .then(|| ((lo + hi - text_width) / 2.0, text.to_string()))
        };
        let mut texts = Vec::new();
        let mut dividers = Vec::new();
        for segment in &band.segments {
            let (lo, hi) = clip(segment.lo_hz, segment.hi_hz);
            if hi <= lo {
                continue;
            }
            if lo > x0 + 0.5 {
                dividers.push(lo);
            }
            let full = format!("{} {}", band.name, segment.name);
            if let Some(text) =
                centred(&full, (lo, hi)).or_else(|| centred(&segment.name, (lo, hi)))
            {
                texts.push(text);
            }
        }
        // The band's own name where no segment had room for one, or none
        // is in view.
        if texts.is_empty() {
            texts.extend(centred(&band.name, (x0, x1)));
        }
        dividers.dedup();
        bars.push(Bar {
            x0,
            x1,
            lane,
            kind: band.kind,
            texts,
            dividers,
        });
    }
    bars
}

fn place_labels(
    mut candidates: Vec<Station>,
    view: View,
    width: f64,
    rows: usize,
    measure: &mut dyn FnMut(&str) -> f64,
) -> Vec<Placed> {
    // Where names crowd, what the user marked comes first, then what the
    // plan files name one by one, then the broadcasters of the fetched
    // schedules, then the rest of those; each in order of frequency.
    candidates.sort_by_key(|station| match (station.kind, &station.schedule) {
        (Kind::Bookmark, _) => 0,
        (_, None) => 1,
        (Kind::Broadcast, Some(_)) => 2,
        (_, Some(_)) => 3,
    });
    candidates.truncate(MAX_CANDIDATES);

    let mut taken: Vec<Vec<(f64, f64)>> = vec![Vec::new(); rows];
    let mut placed = Vec::new();
    for station in candidates {
        let tick = view.x_of(station.freq_hz) * width;
        let label_width = measure(&station.name) + 2.0 * LABEL_PAD;
        // To the right of its tick, or to the left near the right edge.
        let mut left = tick + TICK_GAP;
        if left + label_width > width {
            left = tick - TICK_GAP - label_width;
        }
        if left < 0.0 {
            continue;
        }
        let right = left + label_width;
        let free = |row: &Vec<(f64, f64)>| {
            row.iter()
                .all(|&(from, to)| right + LABEL_GAP <= from || to + LABEL_GAP <= left)
        };
        if let Some(row) = taken.iter().position(free) {
            taken[row].push((left, right));
            placed.push(Placed {
                tick,
                left,
                width: label_width,
                row,
                station,
            });
        }
    }
    placed.sort_by(|a, b| a.tick.total_cmp(&b.tick));
    placed
}

#[cfg(test)]
mod tests {
    use super::*;
    use hugin_bandplan::PlanFile;

    /// A Monday, at noon.
    const NOW: UtcTime = UtcTime(1_797_249_600);

    /// Seven pixels a letter.
    fn measure(text: &str) -> f64 {
        text.chars().count() as f64 * 7.0
    }

    fn plan(text: &str) -> Plan {
        Plan::from_files([PlanFile::parse(text).expect("parses")])
    }

    fn forty() -> Plan {
        plan(
            r#"
            [[band]]
            name = "40 m"
            lo = 7_000_000
            hi = 7_200_000
            kind = "amateur"
            segment = [
              { name = "CW", lo = 7_000_000, hi = 7_040_000 },
              { name = "all modes", lo = 7_040_000, hi = 7_200_000 },
            ]
            [[band]]
            name = "41 m"
            lo = 7_200_000
            hi = 7_450_000
            kind = "broadcast"
            [[band]]
            name = "odd"
            lo = 7_100_000
            hi = 7_300_000
            [[band]]
            name = "third"
            lo = 7_150_000
            hi = 7_250_000
            "#,
        )
    }

    fn laid(plan: &Plan, view: View, rows: usize) -> Annotations {
        lay_out(plan, view, NOW, 1000.0, (true, true), rows, &mut measure)
    }

    #[test]
    fn bars_are_clipped_to_the_view_and_kept_apart() {
        // 6.9 to 7.4 MHz across 1000 pixels: 2 pixels a kilohertz.
        let all = laid(&forty(), View::new(7_150_000.0, 500_000.0), 3);
        let bar = |name: &str| {
            all.bars
                .iter()
                .find(|bar| bar.texts.iter().any(|(_, text)| text.contains(name)))
                .unwrap_or_else(|| panic!("no bar says {name}"))
        };
        let forty = bar("40 m");
        assert_eq!((forty.x0, forty.x1, forty.lane), (200.0, 600.0, 0));
        assert_eq!(forty.dividers, [280.0]);
        let texts: Vec<&str> = forty.texts.iter().map(|(_, text)| text.as_str()).collect();
        assert_eq!(texts, ["40 m CW", "40 m all modes"]);
        // Cut off at the right edge of the display.
        let forty_one = bar("41 m");
        assert_eq!(
            (forty_one.x0, forty_one.x1, forty_one.lane),
            (600.0, 1000.0, 0)
        );
        // Over the other two: the second lane. A third has nowhere to go.
        assert_eq!(bar("odd").lane, 1);
        assert_eq!(all.bars.len(), 3);
        assert_eq!(all.strip_height(), 2.0 * LANE_HEIGHT);
        for bar in &all.bars {
            assert!(bar.x0 >= 0.0 && bar.x1 <= 1000.0 && bar.x0 < bar.x1);
            for (x, text) in &bar.texts {
                assert!(*x >= bar.x0 && x + measure(text) <= bar.x1, "{text}");
            }
        }
    }

    #[test]
    fn a_name_stays_in_sight_inside_its_band() {
        // Wholly inside the CW segment.
        let inside = laid(&forty(), View::new(7_020_000.0, 10_000.0), 3);
        assert_eq!(inside.bars.len(), 1);
        let (x, text) = &inside.bars[0].texts[0];
        assert_eq!(text, "40 m CW");
        assert_eq!(*x, (1000.0 - measure(text)) / 2.0);
        assert!(inside.bars[0].dividers.is_empty());
    }

    #[test]
    fn a_band_too_narrow_for_a_name_is_still_drawn() {
        let wide = laid(&forty(), View::new(15_000_000.0, 30_000_000.0), 3);
        let bar = &wide.bars[0];
        assert!(bar.texts.is_empty());
        assert!(bar.x1 - bar.x0 >= 2.0);
    }

    fn crowded() -> Plan {
        let mut text = String::new();
        for index in 0..40 {
            text.push_str(&format!(
                "[[station]]\nfreq = {}\nname = \"station {index}\"\n",
                7_000_000 + index * 1000
            ));
        }
        text.push_str("[[station]]\nfreq = 7_020_500\nname = \"mine\"\nkind = \"bookmark\"\n");
        plan(&text)
    }

    #[test]
    fn labels_do_not_lie_over_one_another() {
        // 100 kHz across 1000 pixels: a station every ten pixels.
        let view = View::new(7_020_000.0, 100_000.0);
        let all = laid(&crowded(), view, 3);
        assert!(all.labels.len() > 10 && all.labels.len() < 41);
        for (index, a) in all.labels.iter().enumerate() {
            assert!(a.row < 3);
            assert!(a.left >= 0.0 && a.left + a.width <= 1000.0);
            for b in &all.labels[index + 1..] {
                let apart = a.left + a.width <= b.left || b.left + b.width <= a.left;
                assert!(a.row != b.row || apart, "{a:?} over {b:?}");
            }
        }
        // By frequency, whatever order they were placed in.
        assert!(
            all.labels
                .windows(2)
                .all(|pair| pair[0].tick <= pair[1].tick)
        );
        // What the user marked is there, crowd or no crowd.
        assert!(all.labels.iter().any(|label| label.station.name == "mine"));
        // Fewer rows hold fewer names.
        let one = laid(&crowded(), view, 1);
        assert!(one.labels.len() < all.labels.len());
        assert!(one.labels.iter().all(|label| label.row == 0));
        assert!(laid(&crowded(), view, 0).labels.is_empty());
    }

    #[test]
    fn a_label_is_found_under_the_pointer() {
        let all = laid(&crowded(), View::new(7_020_000.0, 20_000.0), 3);
        let index = 2;
        let label = &all.labels[index];
        assert_eq!(
            all.label_at(label.left + 1.0, label.top() + 1.0),
            Some(index)
        );
        assert_eq!(all.label_at(label.left + 1.0, label.top() - 3.0), None);
        assert_eq!(all.label_at(label.left - 2.0, label.top() + 1.0), None);
    }

    #[test]
    fn near_the_right_edge_a_label_goes_left_of_its_tick() {
        let one = plan("[[station]]\nfreq = 7_099_000\nname = \"at the edge\"\n");
        let all = laid(&one, View::new(7_050_000.0, 100_000.0), 3);
        let label = &all.labels[0];
        assert_eq!(label.tick, 990.0);
        assert!(label.left + label.width < label.tick);
    }

    #[test]
    fn only_what_is_on_the_air_gets_a_name() {
        let two = plan(
            r#"
            station = [
              { freq = 7_010_000, name = "Morning", schedule = { time = "0600-0800" } },
              { freq = 7_020_000, name = "Noon", schedule = { time = "1100-1300" } },
            ]
            "#,
        );
        let all = laid(&two, View::new(7_050_000.0, 100_000.0), 3);
        assert_eq!(all.labels.len(), 1);
        assert_eq!(all.labels[0].station.name, "Noon");
    }

    #[test]
    fn what_the_plan_names_itself_is_not_crowded_out_by_schedules() {
        let mut text = String::from("station = [\n");
        for index in 0..30 {
            text.push_str(&format!(
                "{{ freq = {}, name = \"scheduled {index}\", kind = \"utility\", \
                 schedule = {{ time = \"0000-2400\" }} }},\n",
                7_000_000 + index * 300
            ));
        }
        text.push_str("{ freq = 7_008_000, name = \"FT8\", kind = \"digital\" },\n]\n");
        // One row, and thirty names that would each fill the place.
        let all = laid(&plan(&text), View::new(7_005_000.0, 20_000.0), 1);
        assert!(all.labels.iter().any(|label| label.station.name == "FT8"));
    }

    #[test]
    fn what_is_switched_off_is_not_laid_out() {
        let view = View::new(7_020_000.0, 100_000.0);
        let none = lay_out(
            &crowded(),
            view,
            NOW,
            1000.0,
            (false, false),
            3,
            &mut measure,
        );
        assert_eq!(none, Annotations::default());
        assert_eq!(label_rows(400.0), 3);
        assert_eq!(label_rows(LABEL_TOP + 2.0 * LANE_HEIGHT + LABEL_ROW), 1);
        assert_eq!(label_rows(60.0), 0);
    }
}
