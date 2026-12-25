//! Settings of the channel being listened to: its mode, the filter
//! presets of that mode, then whatever its demodulator offers.

use super::choice_row::ChoiceRow;
use super::panel_action::{ActionHandler, PanelAction};
use crate::param_group::ParamGroup;
use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use hugin_proto::{ChannelState, DemodDesc};
use std::cell::RefCell;
use std::rc::Rc;

mod imp {
    use super::*;

    pub struct ChannelSection {
        /// A button for each demodulator of the engine.
        pub(super) modes: Rc<ChoiceRow>,
        /// Demodulator ids, in the order of the buttons.
        pub(super) mode_ids: RefCell<Vec<String>>,
        /// A button for each filter preset of the mode.
        pub(super) presets: Rc<ChoiceRow>,
        pub(super) params: Rc<ParamGroup>,
        pub(super) on_action: RefCell<Option<ActionHandler>>,
    }

    impl Default for ChannelSection {
        fn default() -> Self {
            ChannelSection {
                modes: ChoiceRow::new("mode", "Demodulator"),
                mode_ids: RefCell::new(Vec::new()),
                presets: ChoiceRow::new("filter", "Filter preset"),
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
            obj.set_spacing(crate::theme::GAP);
            obj.append(self.modes.widget());
            obj.append(self.presets.widget());
            obj.append(self.params.widget());

            self.modes.on_choose(glib::clone!(
                #[weak]
                obj,
                move |index| {
                    let imp = obj.imp();
                    let id = imp.mode_ids.borrow().get(index).cloned();
                    if let Some(id) = id {
                        imp.emit(PanelAction::Mode(id));
                    }
                }
            ));
            self.presets.on_choose(glib::clone!(
                #[weak]
                obj,
                move |index| obj.imp().emit(PanelAction::Preset(index))
            ));
            // The group only reports what the user changes.
            self.params.on_change(glib::clone!(
                #[weak]
                obj,
                move |id, value| obj
                    .imp()
                    .emit(PanelAction::ChannelParam(id.to_string(), value))
            ));
        }
    }

    impl WidgetImpl for ChannelSection {}
    impl BoxImpl for ChannelSection {}

    impl ChannelSection {
        fn emit(&self, action: PanelAction) {
            let handler = self.on_action.borrow().clone();
            if let Some(handler) = handler {
                handler(action);
            }
        }
    }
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

    /// Shows the engine's demodulators and which of them, `mode`, is in
    /// use: the channel's, or the one a channel would start with.
    pub fn show_modes(&self, demods: &[DemodDesc], mode: Option<&str>) {
        let imp = self.imp();
        let names: Vec<String> = demods.iter().map(|demod| demod.name.clone()).collect();
        *imp.mode_ids.borrow_mut() = demods.iter().map(|demod| demod.id.clone()).collect();
        let active = mode.and_then(|mode| demods.iter().position(|demod| demod.id == mode));
        imp.modes.show(&names, active);
    }

    /// Shows the settings of `channel`, or that there is none, with the
    /// filter presets of its mode by their labels and which of them is in
    /// use, if any.
    pub fn show(&self, channel: Option<&ChannelState>, presets: &[String], active: Option<usize>) {
        let imp = self.imp();
        imp.params
            .update(channel.map_or(&[][..], |channel| &channel.params));
        let presets = if channel.is_some() { presets } else { &[] };
        imp.presets.show(presets, active);
    }
}

impl Default for ChannelSection {
    fn default() -> Self {
        ChannelSection::new()
    }
}
