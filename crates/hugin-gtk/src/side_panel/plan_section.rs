//! The band plan beside the display: where the channel is tuned, the known
//! frequencies in view as a list to tune from, and what of it is drawn.

use super::panel_action::{ActionHandler, PanelAction};
use crate::annotation_settings::AnnotationSettings;
use crate::format::format_hz;
use crate::param_group::row;
use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use hugin_bandplan::Station;
use std::cell::{Cell, RefCell};

/// Most stations listed; with more in view the list is of little use, and
/// zooming in is.
const MAX_ROWS: usize = 100;

/// Height the list may grow to before it scrolls, in pixels.
const LIST_HEIGHT: i32 = 240;

/// Height the list keeps for each of its first rows, in pixels: inside the
/// panel's own scrolling it would otherwise be given next to none.
const ROW_HEIGHT: i32 = 30;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct PlanSection {
        pub(super) bands: gtk::Switch,
        pub(super) labels: gtk::Switch,
        /// Where the channel is tuned, in words.
        pub(super) here: gtk::Label,
        pub(super) list: gtk::ListBox,
        pub(super) scroller: gtk::ScrolledWindow,
        /// How many stations are in view but not listed.
        pub(super) more: gtk::Label,
        pub(super) bookmark: gtk::Button,
        /// Something to say of the plan itself.
        pub(super) note: gtk::Label,
        /// The stations the list was built for.
        pub(super) listed: RefCell<Vec<Station>>,
        /// Controls are being set by the program, not by the user.
        pub(super) syncing: Cell<bool>,
        pub(super) on_action: RefCell<Option<ActionHandler>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for PlanSection {
        const NAME: &'static str = "HuginPlanSection";
        type Type = super::PlanSection;
        type ParentType = gtk::Box;
    }

    impl ObjectImpl for PlanSection {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.set_orientation(gtk::Orientation::Vertical);
            obj.set_spacing(crate::theme::GAP);
            self.bands.set_tooltip_text(Some(
                "Show the bands as a strip along the bottom of the spectrum",
            ));
            self.labels
                .set_tooltip_text(Some("Show the names of known frequencies on the spectrum"));

            self.here.set_xalign(0.0);
            self.here.set_wrap(true);
            obj.append(&self.here);

            self.list.set_selection_mode(gtk::SelectionMode::None);
            self.list.set_activate_on_single_click(true);
            self.list.add_css_class("boxed-list");
            self.scroller
                .set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
            self.scroller.set_propagate_natural_height(true);
            self.scroller.set_max_content_height(LIST_HEIGHT);
            self.scroller.set_child(Some(&self.list));
            obj.append(&self.scroller);

            self.more.set_xalign(0.0);
            self.more.add_css_class("dim-label");
            obj.append(&self.more);

            self.bookmark.set_label("Bookmark the channel");
            self.bookmark
                .set_tooltip_text(Some("Kept in bookmarks.toml and shown on the display"));
            obj.append(&self.bookmark);

            self.note.set_xalign(0.0);
            self.note.set_wrap(true);
            self.note.add_css_class("dim-label");
            self.note.set_visible(false);
            obj.append(&self.note);

            obj.append(&row("Band strip", &self.bands));
            obj.append(&row("Station names", &self.labels));

            self.list.connect_row_activated(glib::clone!(
                #[weak]
                obj,
                move |_, row| {
                    let imp = obj.imp();
                    let station = usize::try_from(row.index())
                        .ok()
                        .and_then(|index| imp.listed.borrow().get(index).cloned());
                    if let Some(station) = station {
                        imp.tell(PanelAction::Station {
                            freq_hz: station.freq_hz,
                            mode: station.mode,
                        });
                    }
                }
            ));
            self.bookmark.connect_clicked(glib::clone!(
                #[weak]
                obj,
                move |_| obj.imp().tell(PanelAction::Bookmark)
            ));
            self.bands.connect_active_notify(glib::clone!(
                #[weak]
                obj,
                move |switch| {
                    let imp = obj.imp();
                    if !imp.syncing.get() {
                        imp.tell(PanelAction::Bands(switch.is_active()));
                    }
                }
            ));
            self.labels.connect_active_notify(glib::clone!(
                #[weak]
                obj,
                move |switch| {
                    let imp = obj.imp();
                    if !imp.syncing.get() {
                        imp.tell(PanelAction::Labels(switch.is_active()));
                    }
                }
            ));
        }
    }

    impl WidgetImpl for PlanSection {}
    impl BoxImpl for PlanSection {}

    impl PlanSection {
        fn tell(&self, action: PanelAction) {
            let handler = self.on_action.borrow().clone();
            if let Some(handler) = handler {
                handler(action);
            }
        }
    }
}

glib::wrapper! {
    pub struct PlanSection(ObjectSubclass<imp::PlanSection>)
        @extends gtk::Box, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

/// A line of the list: the frequency, the name, and the mode if known.
fn station_row(station: &Station) -> gtk::Box {
    let freq = gtk::Label::new(Some(&format_hz(station.freq_hz, 100.0)));
    freq.add_css_class("numeric");
    freq.add_css_class("dim-label");
    let name = gtk::Label::new(Some(&station.name));
    name.set_xalign(0.0);
    name.set_hexpand(true);
    name.set_ellipsize(gtk::pango::EllipsizeMode::End);
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    line.set_margin_start(8);
    line.set_margin_end(8);
    line.set_margin_top(4);
    line.set_margin_bottom(4);
    line.append(&freq);
    line.append(&name);
    if let Some(mode) = &station.mode {
        let mode = gtk::Label::new(Some(&mode.to_uppercase()));
        mode.add_css_class("dim-label");
        line.append(&mode);
    }
    if !station.note.is_empty() {
        line.set_tooltip_text(Some(&station.note));
    }
    line
}

impl PlanSection {
    pub fn new() -> PlanSection {
        glib::Object::new()
    }

    pub fn on_action(&self, handler: ActionHandler) {
        *self.imp().on_action.borrow_mut() = Some(handler);
    }

    /// Shows where the channel is tuned (`here`, empty outside every
    /// band), the stations in view, whether there is a channel to
    /// bookmark, what of the plan is drawn, and in `note` anything there
    /// is to say of the plan itself (empty for nothing).
    pub fn show(
        &self,
        here: &str,
        stations: &[Station],
        has_channel: bool,
        shown: AnnotationSettings,
        note: &str,
    ) {
        let imp = self.imp();
        imp.note.set_visible(!note.is_empty());
        if imp.note.text() != note {
            imp.note.set_text(note);
        }
        imp.here.set_text(match here {
            "" if has_channel => "Tuned outside every known band",
            "" => "No channel",
            here => here,
        });
        imp.bookmark.set_sensitive(has_channel);

        let listed = &stations[..stations.len().min(MAX_ROWS)];
        if *imp.listed.borrow() != listed {
            while let Some(child) = imp.list.first_child() {
                imp.list.remove(&child);
            }
            for station in listed {
                imp.list.append(&station_row(station));
            }
            *imp.listed.borrow_mut() = listed.to_vec();
        }
        imp.scroller.set_visible(!listed.is_empty());
        imp.scroller
            .set_min_content_height((listed.len() as i32 * ROW_HEIGHT).min(LIST_HEIGHT));
        let unlisted = stations.len() - listed.len();
        imp.more.set_visible(unlisted > 0 || listed.is_empty());
        imp.more.set_text(&match (listed.is_empty(), unlisted) {
            (true, _) => "No known frequencies in view".to_string(),
            (false, unlisted) => format!("and {unlisted} more: zoom in to see them"),
        });

        imp.syncing.set(true);
        imp.bands.set_active(shown.bands);
        imp.labels.set_active(shown.labels);
        imp.syncing.set(false);
    }
}

impl Default for PlanSection {
    fn default() -> Self {
        PlanSection::new()
    }
}
