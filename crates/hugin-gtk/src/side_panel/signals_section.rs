//! The signals the engine finds in what the display shows: a list to
//! tune from, with what is known of each.

use super::panel_action::{ActionHandler, PanelAction};
use crate::format::format_hz;
use crate::found::Found;
use crate::param_group::row;
use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use std::cell::{Cell, RefCell};

/// Most signals listed.
const MAX_ROWS: usize = 100;

/// Height the list may grow to before it scrolls, in pixels.
const LIST_HEIGHT: i32 = 240;

/// Height the list keeps for each of its first rows, in pixels.
const ROW_HEIGHT: i32 = 30;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct SignalsSection {
        pub(super) watch: gtk::Switch,
        pub(super) summary: gtk::Label,
        pub(super) list: gtk::ListBox,
        pub(super) scroller: gtk::ScrolledWindow,
        /// The signals the list was built for.
        pub(super) listed: RefCell<Vec<Found>>,
        /// Controls are being set by the program, not by the user.
        pub(super) syncing: Cell<bool>,
        pub(super) on_action: RefCell<Option<ActionHandler>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for SignalsSection {
        const NAME: &'static str = "HuginSignalsSection";
        type Type = super::SignalsSection;
        type ParentType = gtk::Box;
    }

    impl ObjectImpl for SignalsSection {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.set_orientation(gtk::Orientation::Vertical);
            obj.set_spacing(6);

            obj.append(&row("Find signals", &self.watch));
            self.summary.set_xalign(0.0);
            self.summary.set_wrap(true);
            self.summary.add_css_class("dim-label");
            obj.append(&self.summary);

            self.list.set_selection_mode(gtk::SelectionMode::None);
            self.list.set_activate_on_single_click(true);
            self.list.add_css_class("boxed-list");
            self.scroller
                .set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
            self.scroller.set_propagate_natural_height(true);
            self.scroller.set_max_content_height(LIST_HEIGHT);
            self.scroller.set_child(Some(&self.list));
            obj.append(&self.scroller);

            self.list.connect_row_activated(glib::clone!(
                #[weak]
                obj,
                move |_, row| {
                    let imp = obj.imp();
                    let peak_hz = usize::try_from(row.index())
                        .ok()
                        .and_then(|index| imp.listed.borrow().get(index).map(|f| f.peak_hz));
                    if let Some(peak_hz) = peak_hz {
                        imp.tell(PanelAction::Signal(peak_hz));
                    }
                }
            ));
            self.watch.connect_active_notify(glib::clone!(
                #[weak]
                obj,
                move |switch| {
                    let imp = obj.imp();
                    if !imp.syncing.get() {
                        imp.tell(PanelAction::FindSignals(switch.is_active()));
                    }
                }
            ));
        }
    }

    impl WidgetImpl for SignalsSection {}
    impl BoxImpl for SignalsSection {}

    impl SignalsSection {
        fn tell(&self, action: PanelAction) {
            let handler = self.on_action.borrow().clone();
            if let Some(handler) = handler {
                handler(action);
            }
        }
    }
}

glib::wrapper! {
    pub struct SignalsSection(ObjectSubclass<imp::SignalsSection>)
        @extends gtk::Box, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

/// A line of the list: where the signal is strongest, how wide it is,
/// and what is known of it.
fn signal_row(found: &Found) -> gtk::Box {
    let freq = gtk::Label::new(Some(&format_hz(found.peak_hz, 10.0)));
    freq.add_css_class("numeric");
    let what = gtk::Label::new(Some(found.words()));
    what.set_xalign(0.0);
    what.set_hexpand(true);
    what.set_ellipsize(gtk::pango::EllipsizeMode::End);
    if found.unknown() {
        what.add_css_class("dim-label");
    }
    let width = gtk::Label::new(Some(&found.width()));
    width.add_css_class("dim-label");
    width.add_css_class("numeric");
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    line.set_margin_start(8);
    line.set_margin_end(8);
    line.set_margin_top(4);
    line.set_margin_bottom(4);
    line.append(&freq);
    line.append(&what);
    line.append(&width);
    line.set_tooltip_text(Some(&format!(
        "{:.0} dBFS at its strongest",
        found.peak_dbfs
    )));
    line
}

impl SignalsSection {
    pub fn new() -> SignalsSection {
        glib::Object::new()
    }

    pub fn on_action(&self, handler: ActionHandler) {
        *self.imp().on_action.borrow_mut() = Some(handler);
    }

    /// Shows the signals found in view, and whether signals are looked
    /// for at all.
    pub fn show(&self, found: &[Found], watching: bool) {
        let imp = self.imp();
        imp.syncing.set(true);
        imp.watch.set_active(watching);
        imp.syncing.set(false);

        let listed = &found[..found.len().min(MAX_ROWS)];
        if *imp.listed.borrow() != listed {
            while let Some(child) = imp.list.first_child() {
                imp.list.remove(&child);
            }
            for found in listed {
                imp.list.append(&signal_row(found));
            }
            *imp.listed.borrow_mut() = listed.to_vec();
        }
        imp.scroller.set_visible(watching && !listed.is_empty());
        imp.scroller
            .set_min_content_height((listed.len() as i32 * ROW_HEIGHT).min(LIST_HEIGHT));

        let unknown = found.iter().filter(|found| found.unknown()).count();
        imp.summary.set_text(&match (watching, found.len()) {
            (false, _) => "Not looking for signals".to_string(),
            (true, 0) => "No signals in view".to_string(),
            (true, all) => format!("{all} in view, {unknown} of them not in the band plan"),
        });
    }
}

impl Default for SignalsSection {
    fn default() -> Self {
        SignalsSection::new()
    }
}
