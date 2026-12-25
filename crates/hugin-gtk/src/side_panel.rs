//! The panel of settings beside the display, in sections ordered by how
//! often they are used: the channel being listened to, the band plan
//! around it, the conditions, the receiver hardware, and the display.

mod channel_section;
mod choice_row;
mod conditions_section;
mod display_section;
mod panel_action;
mod plan_section;
mod rate_label;
mod receiver_section;

pub use panel_action::PanelAction;

use crate::annotation_settings::AnnotationSettings;
use crate::display_settings::DisplaySettings;
use crate::panel_settings::PanelSettings;
use crate::theme::{GAP, MARGIN};
use channel_section::ChannelSection;
use conditions_section::ConditionsSection;
use display_section::DisplaySection;
use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use hugin_bandplan::Station;
use hugin_prop::Report;
use hugin_proto::{ChannelState, DemodDesc, EngineState};
use panel_action::ActionHandler;
use plan_section::PlanSection;
use receiver_section::ReceiverSection;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// A titled, collapsible part of the panel.
fn section(title: &str, content: &impl IsA<gtk::Widget>) -> gtk::Expander {
    content.set_margin_top(GAP);
    content.set_margin_bottom(MARGIN);
    let heading = gtk::Label::new(Some(title));
    heading.add_css_class("heading");
    let expander = gtk::Expander::new(None);
    expander.set_label_widget(Some(&heading));
    expander.set_expanded(true);
    expander.set_child(Some(content));
    expander
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct SidePanel {
        /// The sections' frames, in the order they are shown.
        pub(super) expanders: RefCell<Vec<gtk::Expander>>,
        /// The sections are being opened by the program, not by the user.
        pub(super) syncing: Cell<bool>,
        pub(super) channel: ChannelSection,
        pub(super) plan: PlanSection,
        pub(super) conditions: ConditionsSection,
        pub(super) receiver: ReceiverSection,
        pub(super) display: DisplaySection,
        pub(super) on_action: RefCell<Option<ActionHandler>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for SidePanel {
        const NAME: &'static str = "HuginSidePanel";
        type Type = super::SidePanel;
        type ParentType = gtk::Box;
    }

    impl ObjectImpl for SidePanel {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.set_hexpand(false);

            let sections = gtk::Box::new(gtk::Orientation::Vertical, GAP);
            sections.set_margin_start(MARGIN);
            sections.set_margin_end(MARGIN);
            sections.set_margin_top(MARGIN);
            sections.set_margin_bottom(MARGIN);
            let parts: [(&str, &gtk::Widget); 5] = [
                ("Channel", self.channel.upcast_ref()),
                ("Band plan", self.plan.upcast_ref()),
                ("Conditions", self.conditions.upcast_ref()),
                ("Receiver", self.receiver.upcast_ref()),
                ("Display", self.display.upcast_ref()),
            ];
            let mut expanders = Vec::new();
            for (index, (title, content)) in parts.into_iter().enumerate() {
                // A thin line between one section and the next.
                if index > 0 {
                    sections.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
                }
                let expander = section(title, content);
                expander.connect_expanded_notify(glib::clone!(
                    #[weak]
                    obj,
                    move |_| obj.imp().sections_changed()
                ));
                sections.append(&expander);
                expanders.push(expander);
            }
            self.expanders.replace(expanders);

            let scroller = gtk::ScrolledWindow::new();
            scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
            // Never narrower than its rows can be read at; how wide it is
            // beyond that is for the window to say.
            scroller.set_width_request(PanelSettings::MIN_WIDTH);
            scroller.set_hexpand(true);
            scroller.set_vexpand(true);
            scroller.set_child(Some(&sections));
            obj.append(&scroller);

            // Whatever a section reports is passed on.
            let forward: ActionHandler = Rc::new(glib::clone!(
                #[weak]
                obj,
                move |action| {
                    let handler = obj.imp().on_action.borrow().clone();
                    if let Some(handler) = handler {
                        handler(action);
                    }
                }
            ));
            self.channel.on_action(forward.clone());
            self.plan.on_action(forward.clone());
            self.conditions.on_action(forward.clone());
            self.receiver.on_action(forward.clone());
            self.display.on_action(forward);
        }
    }

    impl WidgetImpl for SidePanel {}
    impl BoxImpl for SidePanel {}

    impl SidePanel {
        /// Whether each section is open, in the order they are shown.
        pub(super) fn open(&self) -> [bool; 5] {
            let expanders = self.expanders.borrow();
            std::array::from_fn(|index| {
                expanders
                    .get(index)
                    .is_none_or(|expander| expander.is_expanded())
            })
        }

        /// The user opened or closed a section.
        fn sections_changed(&self) {
            if self.syncing.get() {
                return;
            }
            let handler = self.on_action.borrow().clone();
            if let Some(handler) = handler {
                handler(PanelAction::Sections(self.open()));
            }
        }
    }
}

glib::wrapper! {
    pub struct SidePanel(ObjectSubclass<imp::SidePanel>)
        @extends gtk::Box, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

impl SidePanel {
    pub fn new() -> SidePanel {
        glib::Object::new()
    }

    /// Sets who is told what the user does in the panel.
    pub fn on_action(&self, handler: impl Fn(PanelAction) + 'static) {
        *self.imp().on_action.borrow_mut() = Some(Rc::new(handler));
    }

    pub fn set_revealed(&self, revealed: bool) {
        self.set_visible(revealed);
    }

    /// Opens and closes the sections as `layout` has them.
    pub fn set_layout(&self, layout: PanelSettings) {
        let imp = self.imp();
        imp.syncing.set(true);
        for (expander, open) in imp.expanders.borrow().iter().zip(layout.open()) {
            expander.set_expanded(open);
        }
        imp.syncing.set(false);
    }

    /// Brings the controls in line with the engine. `demods` are the
    /// engine's demodulators and `mode` the one in use; `presets` are the
    /// labels of the filter presets of that mode, and `active` the one in
    /// use, if any.
    pub fn show_state(
        &self,
        state: &EngineState,
        channel: Option<&ChannelState>,
        demods: &[DemodDesc],
        mode: Option<&str>,
        presets: &[String],
        active: Option<usize>,
    ) {
        let imp = self.imp();
        imp.channel.show_modes(demods, mode);
        imp.channel.show(channel, presets, active);
        imp.receiver.show(state.device.as_ref());
        imp.display.show_spectrum(&state.spectrum);
    }

    /// Shows the band plan around the channel: where it is tuned, in
    /// words, the known frequencies in view, whether there is a channel,
    /// what of the plan is drawn on the display, and in `note` anything
    /// there is to say of the plan itself, such as schedules that could
    /// not be fetched.
    pub fn show_plan(
        &self,
        here: &str,
        stations: &[Station],
        has_channel: bool,
        shown: AnnotationSettings,
        note: &str,
    ) {
        self.imp()
            .plan
            .show(here, stations, has_channel, shown, note);
    }

    /// Shows the conditions at the receiver, or without a report how to
    /// get one.
    pub fn show_conditions(&self, report: Option<&Report>, fetching: &str) {
        self.imp().conditions.show(report, fetching);
    }

    /// Shows the scales and layout in use.
    pub fn show_display(&self, display: DisplaySettings) {
        self.imp().display.show_display(display);
    }
}

impl Default for SidePanel {
    fn default() -> Self {
        SidePanel::new()
    }
}
