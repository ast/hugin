//! The panel of settings beside the display, in sections ordered by how
//! often they are used: the channel being listened to, the band plan
//! around it, the signals found, what one of them may be, the conditions,
//! the receiver hardware, and the display.

mod channel_section;
mod conditions_section;
mod display_section;
mod identify_section;
mod panel_action;
mod plan_section;
mod receiver_section;
mod signals_section;

pub use panel_action::PanelAction;

use crate::annotation_settings::AnnotationSettings;
use crate::display_settings::DisplaySettings;
use crate::found::Found;
use crate::identify::Identified;
use channel_section::ChannelSection;
use conditions_section::ConditionsSection;
use display_section::DisplaySection;
use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use hugin_bandplan::Station;
use hugin_prop::Report;
use hugin_proto::{ChannelState, EngineState};
use identify_section::IdentifySection;
use panel_action::ActionHandler;
use plan_section::PlanSection;
use receiver_section::ReceiverSection;
use signals_section::SignalsSection;
use std::cell::RefCell;
use std::rc::Rc;

/// Width of the panel in pixels.
const PANEL_WIDTH: i32 = 330;

/// A titled, collapsible part of the panel.
fn section(title: &str, content: &impl IsA<gtk::Widget>) -> gtk::Expander {
    content.set_margin_top(6);
    content.set_margin_bottom(10);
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
        pub(super) revealer: gtk::Revealer,
        pub(super) channel: ChannelSection,
        pub(super) plan: PlanSection,
        pub(super) signals: SignalsSection,
        pub(super) identify: IdentifySection,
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

            let sections = gtk::Box::new(gtk::Orientation::Vertical, 4);
            sections.set_margin_start(10);
            sections.set_margin_end(10);
            sections.set_margin_top(8);
            sections.append(&section("Channel", &self.channel));
            sections.append(&section("Band plan", &self.plan));
            sections.append(&section("Signals", &self.signals));
            sections.append(&section("Identify", &self.identify));
            sections.append(&section("Conditions", &self.conditions));
            sections.append(&section("Receiver", &self.receiver));
            sections.append(&section("Display", &self.display));

            let scroller = gtk::ScrolledWindow::new();
            scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
            // A fixed width: the rows inside would otherwise either stretch
            // to take half the window or shrink until their labels are cut
            // off.
            scroller.set_width_request(PANEL_WIDTH);
            scroller.set_hexpand(false);
            scroller.set_child(Some(&sections));

            self.revealer
                .set_transition_type(gtk::RevealerTransitionType::SlideRight);
            self.revealer.set_reveal_child(true);
            self.revealer.set_hexpand(false);
            self.revealer.set_child(Some(&scroller));
            obj.append(&self.revealer);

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
            self.signals.on_action(forward.clone());
            self.identify.on_action(forward.clone());
            self.conditions.on_action(forward.clone());
            self.receiver.on_action(forward.clone());
            self.display.on_action(forward);
        }
    }

    impl WidgetImpl for SidePanel {}
    impl BoxImpl for SidePanel {}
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
        self.imp().revealer.set_reveal_child(revealed);
    }

    /// Brings the controls in line with the engine. `presets` are the labels
    /// of the filter presets of the channel's mode, and `active` the one in
    /// use, if any.
    pub fn show_state(
        &self,
        state: &EngineState,
        channel: Option<&ChannelState>,
        presets: &[String],
        active: Option<usize>,
    ) {
        let imp = self.imp();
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

    /// Shows the signals found among the frequencies in view, and whether
    /// signals are looked for at all.
    pub fn show_signals(&self, found: &[Found], watching: bool) {
        self.imp().signals.show(found, watching);
    }

    /// Shows where an identification stands, and whether there is a
    /// channel to ask about.
    pub fn show_identified(&self, identified: &Identified, has_channel: bool) {
        let section = &self.imp().identify;
        section.set_has_channel(has_channel);
        section.show(identified);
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
