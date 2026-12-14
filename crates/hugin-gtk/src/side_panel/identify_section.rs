//! What the signal the channel is on may be: the kinds of signal the
//! Signal Identification Guide lists that fit where it is and how wide,
//! the best fits first. A click on one opens its page, where it can be
//! heard and seen.

use super::panel_action::{ActionHandler, PanelAction};
use crate::identify::{Identified, Row};
use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use std::cell::RefCell;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct IdentifySection {
        pub(super) ask: gtk::Button,
        /// What was asked about, or what is going on.
        pub(super) subject: gtk::Label,
        pub(super) list: gtk::ListBox,
        pub(super) note: gtk::Label,
        /// What is shown: built again only when it changes.
        pub(super) shown: RefCell<Option<Identified>>,
        pub(super) on_action: RefCell<Option<ActionHandler>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for IdentifySection {
        const NAME: &'static str = "HuginIdentifySection";
        type Type = super::IdentifySection;
        type ParentType = gtk::Box;
    }

    impl ObjectImpl for IdentifySection {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.set_orientation(gtk::Orientation::Vertical);
            obj.set_spacing(6);

            self.ask.set_label("Identify the channel's signal");
            self.ask.set_focus_on_click(false);
            obj.append(&self.ask);

            self.subject.set_xalign(0.0);
            self.subject.set_wrap(true);
            obj.append(&self.subject);

            self.list.set_selection_mode(gtk::SelectionMode::None);
            self.list.set_activate_on_single_click(true);
            self.list.add_css_class("boxed-list");
            obj.append(&self.list);

            self.note.set_xalign(0.0);
            self.note.set_wrap(true);
            self.note.add_css_class("tile-detail");
            obj.append(&self.note);

            self.ask.connect_clicked(glib::clone!(
                #[weak]
                obj,
                move |_| {
                    let handler = obj.imp().on_action.borrow().clone();
                    if let Some(handler) = handler {
                        handler(PanelAction::Identify);
                    }
                }
            ));
            self.list.connect_row_activated(glib::clone!(
                #[weak]
                obj,
                move |_, row| obj.open(row.index())
            ));
            obj.show(&Identified::Idle);
        }
    }

    impl WidgetImpl for IdentifySection {}
    impl BoxImpl for IdentifySection {}
}

glib::wrapper! {
    pub struct IdentifySection(ObjectSubclass<imp::IdentifySection>)
        @extends gtk::Box, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

/// A candidate: its name with how well it fits, what it is, and why it
/// is one.
fn candidate_row(row: &Row) -> gtk::Box {
    let name = gtk::Label::new(Some(&row.name));
    name.set_xalign(0.0);
    name.set_hexpand(true);
    name.set_ellipsize(gtk::pango::EllipsizeMode::End);
    name.add_css_class("heading");
    let fit = gtk::Label::new(Some(&format!("{} %", row.fit)));
    fit.add_css_class("numeric");
    fit.add_css_class("dim-label");
    let top = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    top.append(&name);
    top.append(&fit);

    let line = gtk::Box::new(gtk::Orientation::Vertical, 1);
    line.set_margin_start(8);
    line.set_margin_end(8);
    line.set_margin_top(5);
    line.set_margin_bottom(5);
    line.append(&top);
    for (text, class) in [(&row.summary, "tile-detail"), (&row.why, "tile-caption")] {
        if text.is_empty() {
            continue;
        }
        let label = gtk::Label::new(Some(text));
        label.set_xalign(0.0);
        label.set_wrap(true);
        label.add_css_class(class);
        line.append(&label);
    }
    line.set_tooltip_text(Some(&format!("Opens {}", row.url)));
    line
}

impl IdentifySection {
    pub fn new() -> IdentifySection {
        glib::Object::new()
    }

    pub fn on_action(&self, handler: ActionHandler) {
        *self.imp().on_action.borrow_mut() = Some(handler);
    }

    /// Whether there is a channel to identify the signal of.
    pub fn set_has_channel(&self, has_channel: bool) {
        self.imp().ask.set_sensitive(has_channel);
    }

    /// Shows where an identification stands.
    pub fn show(&self, identified: &Identified) {
        let imp = self.imp();
        if imp.shown.borrow().as_ref() == Some(identified) {
            return;
        }
        while let Some(child) = imp.list.first_child() {
            imp.list.remove(&child);
        }
        let (subject, note) = match identified {
            Identified::Idle => (
                String::new(),
                "Tune to a signal and ask: where it is and how wide is matched against \
                 the kinds of signal sigidwiki.com lists."
                    .to_string(),
            ),
            Identified::Fetching => (
                "Fetching the catalogue from sigidwiki.com, which takes about twenty \
                 seconds…"
                    .to_string(),
                String::new(),
            ),
            Identified::Failed(reason) => (
                "There is no catalogue to identify by.".to_string(),
                reason.clone(),
            ),
            Identified::Done { subject, rows } => {
                for row in rows {
                    imp.list.append(&candidate_row(row));
                }
                (
                    subject.words(),
                    if rows.is_empty() {
                        "Nothing the catalogue lists fits.".to_string()
                    } else {
                        "Kinds of signal that fit, from sigidwiki.com; a click opens the \
                         page. The figure ranks them and is no likelihood."
                            .to_string()
                    },
                )
            }
        };
        imp.subject.set_text(&subject);
        imp.subject.set_visible(!subject.is_empty());
        imp.note.set_text(&note);
        imp.note.set_visible(!note.is_empty());
        imp.list.set_visible(imp.list.first_child().is_some());
        imp.shown.replace(Some(identified.clone()));
    }

    /// Opens the page of the candidate in a row of the list.
    fn open(&self, index: i32) {
        let url = match self.imp().shown.borrow().as_ref() {
            Some(Identified::Done { rows, .. }) => usize::try_from(index)
                .ok()
                .and_then(|index| rows.get(index))
                .map(|row| row.url.clone()),
            _ => None,
        };
        let Some(url) = url.filter(|url| url.starts_with("https://")) else {
            return;
        };
        let window = self.root().and_downcast::<gtk::Window>();
        gtk::UriLauncher::new(&url).launch(
            window.as_ref(),
            gtk::gio::Cancellable::NONE,
            move |result| {
                if let Err(reason) = result {
                    eprintln!("hugin-gtk: could not open {url}: {reason}");
                }
            },
        );
    }
}

impl Default for IdentifySection {
    fn default() -> Self {
        IdentifySection::new()
    }
}
