//! What is said over the display when it has nothing to show: that the
//! engine is being connected to, that no receiver is open, or what has
//! gone wrong. In the middle of where the spectrum would be, which is
//! where one looks.

use gtk::prelude::*;

/// A few words and, under them, what there is to do about it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NoticeText {
    pub title: String,
    pub detail: String,
}

/// The box with the words. It takes no clicks: the display under it
/// works as ever.
pub struct Notice {
    root: gtk::Box,
    title: gtk::Label,
    detail: gtk::Label,
}

impl Notice {
    pub fn new() -> Notice {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 4);
        root.add_css_class("notice");
        root.set_halign(gtk::Align::Center);
        root.set_valign(gtk::Align::Center);
        root.set_can_target(false);
        let title = gtk::Label::new(None);
        title.add_css_class("notice-title");
        let detail = gtk::Label::new(None);
        detail.add_css_class("notice-detail");
        detail.set_wrap(true);
        detail.set_max_width_chars(56);
        detail.set_justify(gtk::Justification::Center);
        root.append(&title);
        root.append(&detail);
        Notice {
            root,
            title,
            detail,
        }
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Shows the words, or with `None` nothing at all.
    pub fn show(&self, text: Option<&NoticeText>) {
        self.root.set_visible(text.is_some());
        if let Some(text) = text {
            self.title.set_text(&text.title);
            self.detail.set_text(&text.detail);
            self.detail.set_visible(!text.detail.is_empty());
        }
    }
}

impl Default for Notice {
    fn default() -> Self {
        Notice::new()
    }
}
