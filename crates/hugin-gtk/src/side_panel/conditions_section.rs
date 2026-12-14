//! The conditions at the receiver: the sun, the space weather, and a
//! rough guess at which bands carry over long distances.

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use hugin_bandplan::Kind;
use hugin_prop::{Rating, Report};
use std::cell::RefCell;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct ConditionsSection {
        pub(super) text: gtk::Label,
        /// What is shown: set again only when it changes.
        pub(super) shown: RefCell<String>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ConditionsSection {
        const NAME: &'static str = "HuginConditionsSection";
        type Type = super::ConditionsSection;
        type ParentType = gtk::Box;
    }

    impl ObjectImpl for ConditionsSection {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.set_orientation(gtk::Orientation::Vertical);
            self.text.set_xalign(0.0);
            self.text.set_wrap(true);
            self.text.set_selectable(true);
            obj.append(&self.text);
        }
    }

    impl WidgetImpl for ConditionsSection {}
    impl BoxImpl for ConditionsSection {}
}

glib::wrapper! {
    pub struct ConditionsSection(ObjectSubclass<imp::ConditionsSection>)
        @extends gtk::Box, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

/// The words for a report, as Pango markup; without one, how to get one.
/// `fetching` says why the space weather is missing or old, if there is
/// something to say of that.
pub fn words(report: Option<&Report>, fetching: &str) -> String {
    let escape = |text: &str| glib::markup_escape_text(text).to_string();
    let Some(report) = report else {
        return "The engine has not been told where the receiver is. Start it with \
                <tt>hugind --location 57.71,11.97</tt>, or say \
                <tt>hugin-ctl location JO57xr</tt>."
            .to_string();
    };
    let mut lines = vec![
        escape(&report.place.to_string()),
        format!("<b>Sun</b>  {}", escape(&report.sun_line())),
    ];
    let (Some(weather), Some(estimate)) = (report.weather_line(), report.estimate_line()) else {
        lines.push(match fetching {
            "" => "<b>Space weather</b>  not fetched yet".to_string(),
            why => format!("<b>Space weather</b>  not at hand. {}", escape(why)),
        });
        lines.push(String::new());
        lines.push(
            "<small>Without it there is no estimate of the bands; everything else \
             works as usual.</small>"
                .to_string(),
        );
        return lines.join("\n");
    };
    lines.push(format!("<b>Space weather</b>  {}", escape(&weather)));
    if !fetching.is_empty() {
        lines.push(format!("<small>{}</small>", escape(fetching)));
    }
    lines.push(format!("<b>Estimate</b>  {}", escape(&estimate)));
    for (kind, title) in [(Kind::Amateur, "Amateur"), (Kind::Broadcast, "Broadcast")] {
        lines.push(String::new());
        lines.push(format!("<b>{title} bands</b>"));
        for (rating, colour) in [
            (Rating::Good, "#57e389"),
            (Rating::Fair, "#f8e45c"),
            (Rating::Closed, "#9a9996"),
        ] {
            let bands = report.bands_rated(kind, rating);
            if !bands.is_empty() {
                lines.push(format!(
                    "<span foreground=\"{colour}\">{}</span>  {}",
                    rating.name(),
                    escape(&bands)
                ));
            }
        }
    }
    lines.push(String::new());
    lines.push(
        "<small>A rule of thumb from the sun's height and the space weather, \
         not a measurement.</small>"
            .to_string(),
    );
    lines.join("\n")
}

impl ConditionsSection {
    pub fn new() -> ConditionsSection {
        glib::Object::new()
    }

    /// Shows the conditions, or without a report how to get one, and why
    /// the space weather is missing or old, if `fetching` says.
    pub fn show(&self, report: Option<&Report>, fetching: &str) {
        let imp = self.imp();
        let words = words(report, fetching);
        if *imp.shown.borrow() != words {
            imp.text.set_markup(&words);
            imp.shown.replace(words);
        }
    }
}

impl Default for ConditionsSection {
    fn default() -> Self {
        ConditionsSection::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hugin_bandplan::{Plan, PlanFile, UtcTime};
    use hugin_prop::SpaceWeather;
    use hugin_types::Location;

    #[test]
    fn the_words_say_what_is_known_and_how_to_learn_the_rest() {
        assert!(words(None, "").contains("hugind --location"));

        let plan = Plan::from_files([PlanFile::parse(
            "band = [{ name = \"40 m\", lo = 7_000_000, hi = 7_200_000, kind = \"amateur\" }]",
        )
        .unwrap()]);
        let place = Location::new(57.71, 11.97).unwrap();
        let now = UtcTime::from_date(2026, 12, 14, 9, 21);
        let bare = Report::new(place, None, &plan, now);
        // Off the net: said, with the reason, and that the rest works.
        let text = words(Some(&bare), "It could not be fetched: no route <to> host");
        assert!(text.contains("no route &lt;to&gt; host"), "{text}");
        assert!(text.contains("everything else works as usual"));
        let text = words(Some(&bare), "");
        assert!(text.contains("JO57xr") && text.contains("<b>Sun</b>  day"));
        assert!(text.contains("not fetched yet"));

        let weather = SpaceWeather {
            solar_flux: 105.0,
            kp: 2.0,
            radio_blackout: 0,
            radiation_storm: 0,
            geomagnetic_storm: 0,
        };
        let full = Report::new(place, Some((weather, now)), &plan, now);
        let text = words(Some(&full), "It could not be refreshed: timed out");
        assert!(text.contains("<small>It could not be refreshed: timed out</small>"));
        assert!(text.contains("solar flux 105"));
        assert!(text.contains(">good</span>  40 m"), "{text}");
        // No heading for kinds of band there are none of... but one for each kind.
        assert!(text.contains("<b>Broadcast bands</b>"));
        assert!(text.contains("not a measurement"));
    }
}
