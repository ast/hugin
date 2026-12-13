//! The line of text under the display.

use crate::status::Status;
use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct StatusBar {
        pub(super) label: gtk::Label,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for StatusBar {
        const NAME: &'static str = "HuginStatusBar";
        type Type = super::StatusBar;
        type ParentType = gtk::Box;
    }

    impl ObjectImpl for StatusBar {
        fn constructed(&self) {
            self.parent_constructed();
            let label = &self.label;
            label.set_text("Connecting to the engine…");
            label.set_xalign(0.0);
            label.set_hexpand(true);
            label.set_margin_start(8);
            label.set_margin_end(8);
            label.set_margin_top(4);
            label.set_margin_bottom(4);
            label.set_ellipsize(gtk::pango::EllipsizeMode::End);
            self.obj().append(label);
        }
    }

    impl WidgetImpl for StatusBar {}
    impl BoxImpl for StatusBar {}
}

glib::wrapper! {
    pub struct StatusBar(ObjectSubclass<imp::StatusBar>)
        @extends gtk::Box, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

impl StatusBar {
    pub fn new() -> StatusBar {
        glib::Object::new()
    }

    pub fn show(&self, status: &Status) {
        self.imp().label.set_text(&status.text());
    }
}

impl Default for StatusBar {
    fn default() -> Self {
        StatusBar::new()
    }
}
