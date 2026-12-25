//! The line of text under the display.

use crate::status::{Severity, Status};
use crate::theme::{GAP, MARGIN};
use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct StatusBar {
        /// Shown with a fault, and only then.
        pub(super) icon: gtk::Image,
        pub(super) message: gtk::Label,
        /// What is being done beside receiving, before the cautions.
        pub(super) activity: gtk::Label,
        /// What is not as wanted, at the end of the line.
        pub(super) cautions: gtk::Label,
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
            let obj = self.obj();
            obj.set_spacing(GAP);
            obj.set_margin_start(MARGIN);
            obj.set_margin_end(MARGIN);
            obj.set_margin_top(GAP - 2);
            obj.set_margin_bottom(GAP - 2);
            obj.add_css_class("status");

            self.icon.set_icon_name(Some("dialog-warning-symbolic"));
            self.icon.add_css_class("status-fault");
            self.icon.set_visible(false);
            self.message.set_text("Connecting to the engine…");
            self.message.set_xalign(0.0);
            self.message.set_hexpand(true);
            self.message.set_ellipsize(gtk::pango::EllipsizeMode::End);
            self.cautions.set_xalign(1.0);
            self.cautions
                .set_ellipsize(gtk::pango::EllipsizeMode::Start);
            self.cautions.add_css_class("status-caution");
            obj.append(&self.icon);
            obj.append(&self.message);
            self.activity.set_xalign(1.0);
            obj.append(&self.activity);
            obj.append(&self.cautions);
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
        let imp = self.imp();
        let (severity, message) = status.message();
        imp.message.set_text(&message);
        // A tooltip has the whole of a line too long for the window.
        imp.message.set_tooltip_text(Some(&message));
        imp.icon.set_visible(severity == Severity::Fault);
        for (class, when) in [
            ("status-fault", Severity::Fault),
            ("status-caution", Severity::Caution),
        ] {
            if severity == when {
                imp.message.add_css_class(class);
            } else {
                imp.message.remove_css_class(class);
            }
        }
        imp.activity.set_text(status.activity());
        imp.cautions.set_text(&status.cautions());
    }
}

impl Default for StatusBar {
    fn default() -> Self {
        StatusBar::new()
    }
}
