use crate::style::legend;
use gtk::glib;
use gtk::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Who is told which of the choices the user took, by its index.
type ChooseHandler = Rc<dyn Fn(usize)>;

/// One of a few, as a row of buttons under what they are: the modes, the
/// filter presets of a mode. None of them need be in use.
pub struct ChoiceRow {
    widget: gtk::Box,
    row: gtk::Box,
    buttons: RefCell<Vec<gtk::ToggleButton>>,
    labels: RefCell<Vec<String>>,
    /// Said in a button's tooltip before its label.
    what: String,
    /// Buttons are being set by the program, not by the user.
    syncing: Cell<bool>,
    on_choose: RefCell<Option<ChooseHandler>>,
}

impl ChoiceRow {
    /// A row of choices, named `name` above it. A button's tooltip is
    /// `what` and its label. Hidden until it has choices to show.
    pub fn new(name: &str, what: &str) -> Rc<ChoiceRow> {
        let widget = gtk::Box::new(gtk::Orientation::Vertical, 2);
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        row.add_css_class("linked");
        row.set_homogeneous(true);
        widget.append(&legend(name));
        widget.append(&row);
        widget.set_visible(false);
        Rc::new(ChoiceRow {
            widget,
            row,
            buttons: RefCell::new(Vec::new()),
            labels: RefCell::new(Vec::new()),
            what: what.to_string(),
            syncing: Cell::new(false),
            on_choose: RefCell::new(None),
        })
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.widget
    }

    /// Sets who is told what the user chooses, but not what `show` sets.
    pub fn on_choose(&self, handler: impl Fn(usize) + 'static) {
        *self.on_choose.borrow_mut() = Some(Rc::new(handler));
    }

    /// Shows the choices by their labels, and which of them is in use, if
    /// any. Without choices the row is not there.
    pub fn show(self: &Rc<Self>, labels: &[String], active: Option<usize>) {
        if *self.labels.borrow() != labels {
            self.build(labels);
        }
        self.widget.set_visible(!labels.is_empty());
        self.syncing.set(true);
        for (index, button) in self.buttons.borrow().iter().enumerate() {
            button.set_active(active == Some(index));
        }
        self.syncing.set(false);
    }

    fn build(self: &Rc<Self>, labels: &[String]) {
        while let Some(child) = self.row.first_child() {
            self.row.remove(&child);
        }
        let mut buttons: Vec<gtk::ToggleButton> = Vec::new();
        for (index, label) in labels.iter().enumerate() {
            let button = gtk::ToggleButton::with_label(label);
            button.set_tooltip_text(Some(&format!("{} {label}", self.what)));
            // One of a group: a click on the one in use leaves it in use.
            button.set_group(buttons.first());
            button.connect_toggled(glib::clone!(
                #[weak(rename_to = choices)]
                self,
                move |button| {
                    if choices.syncing.get() || !button.is_active() {
                        return;
                    }
                    let handler = choices.on_choose.borrow().clone();
                    if let Some(handler) = handler {
                        handler(index);
                    }
                }
            ));
            self.row.append(&button);
            buttons.push(button);
        }
        *self.buttons.borrow_mut() = buttons;
        *self.labels.borrow_mut() = labels.to_vec();
    }
}
