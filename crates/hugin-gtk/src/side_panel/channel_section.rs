//! Settings of the channel being listened to: whatever its demodulator
//! offers.

use super::panel_action::{ActionHandler, PanelAction};
use crate::param_group::ParamGroup;
use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use hugin_proto::ChannelState;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

mod imp {
    use super::*;

    pub struct ChannelSection {
        /// A button for each filter preset of the mode.
        pub(super) presets: gtk::Box,
        pub(super) preset_buttons: RefCell<Vec<gtk::ToggleButton>>,
        pub(super) preset_labels: RefCell<Vec<String>>,
        /// Buttons are being set by the program, not by the user.
        pub(super) syncing: Cell<bool>,
        pub(super) params: Rc<ParamGroup>,
        pub(super) on_action: RefCell<Option<ActionHandler>>,
    }

    impl Default for ChannelSection {
        fn default() -> Self {
            ChannelSection {
                presets: gtk::Box::new(gtk::Orientation::Horizontal, 0),
                preset_buttons: RefCell::new(Vec::new()),
                preset_labels: RefCell::new(Vec::new()),
                syncing: Cell::new(false),
                params: ParamGroup::new(),
                on_action: RefCell::new(None),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ChannelSection {
        const NAME: &'static str = "HuginChannelSection";
        type Type = super::ChannelSection;
        type ParentType = gtk::Box;
    }

    impl ObjectImpl for ChannelSection {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.set_orientation(gtk::Orientation::Vertical);
            obj.set_spacing(6);
            self.presets.add_css_class("linked");
            self.presets.set_homogeneous(true);
            self.presets.set_margin_bottom(4);
            self.presets.set_visible(false);
            obj.append(&self.presets);
            obj.append(self.params.widget());

            // The group only reports what the user changes.
            self.params.on_change(glib::clone!(
                #[weak]
                obj,
                move |id, value| {
                    let handler = obj.imp().on_action.borrow().clone();
                    if let Some(handler) = handler {
                        handler(PanelAction::ChannelParam(id.to_string(), value));
                    }
                }
            ));
        }
    }

    impl WidgetImpl for ChannelSection {}
    impl BoxImpl for ChannelSection {}
}

glib::wrapper! {
    pub struct ChannelSection(ObjectSubclass<imp::ChannelSection>)
        @extends gtk::Box, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

impl ChannelSection {
    pub fn new() -> ChannelSection {
        glib::Object::new()
    }

    pub fn on_action(&self, handler: ActionHandler) {
        *self.imp().on_action.borrow_mut() = Some(handler);
    }

    /// Shows the settings of `channel`, or that there is none, with the
    /// filter presets of its mode by their labels and which of them is in
    /// use, if any.
    pub fn show(&self, channel: Option<&ChannelState>, presets: &[String], active: Option<usize>) {
        let imp = self.imp();
        imp.params
            .update(channel.map_or(&[][..], |channel| &channel.params));

        let presets = if channel.is_some() { presets } else { &[] };
        if *imp.preset_labels.borrow() != presets {
            self.build_presets(presets);
        }
        imp.presets.set_visible(!presets.is_empty());
        imp.syncing.set(true);
        for (index, button) in imp.preset_buttons.borrow().iter().enumerate() {
            button.set_active(active == Some(index));
        }
        imp.syncing.set(false);
    }

    fn build_presets(&self, labels: &[String]) {
        let imp = self.imp();
        while let Some(child) = imp.presets.first_child() {
            imp.presets.remove(&child);
        }
        let mut buttons: Vec<gtk::ToggleButton> = Vec::new();
        for (index, label) in labels.iter().enumerate() {
            let button = gtk::ToggleButton::with_label(label);
            button.set_tooltip_text(Some("Filter width"));
            // One of a group: a click on the one in use leaves it in use.
            button.set_group(buttons.first());
            button.connect_toggled(glib::clone!(
                #[weak(rename_to = section)]
                self,
                move |button| {
                    let imp = section.imp();
                    if imp.syncing.get() || !button.is_active() {
                        return;
                    }
                    let handler = imp.on_action.borrow().clone();
                    if let Some(handler) = handler {
                        handler(PanelAction::Preset(index));
                    }
                }
            ));
            imp.presets.append(&button);
            buttons.push(button);
        }
        *imp.preset_buttons.borrow_mut() = buttons;
        *imp.preset_labels.borrow_mut() = labels.to_vec();
    }
}

impl Default for ChannelSection {
    fn default() -> Self {
        ChannelSection::new()
    }
}
