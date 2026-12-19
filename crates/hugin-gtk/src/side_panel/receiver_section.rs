//! Settings of the receiver hardware: run, sample rate, then whatever the
//! hardware offers.

use super::panel_action::{ActionHandler, PanelAction};
use crate::param_group::{ParamGroup, row};
use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use hugin_proto::DeviceState;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

mod imp {
    use super::*;

    pub struct ReceiverSection {
        pub(super) run: gtk::Switch,
        pub(super) sample_rate: gtk::DropDown,
        pub(super) sample_rate_names: gtk::StringList,
        pub(super) sample_rates: RefCell<Vec<f64>>,
        pub(super) params: Rc<ParamGroup>,
        pub(super) on_action: RefCell<Option<ActionHandler>>,
        /// Controls are being set from engine state, not by the user.
        pub(super) syncing: Cell<bool>,
        /// Whether the receiver streams, and its sample rate, as last
        /// shown or chosen here. A control reporting what these already
        /// say is no news: GTK may tell of a value the program set only
        /// after the program is done setting it.
        pub(super) known_run: Cell<Option<bool>>,
        pub(super) known_rate: Cell<Option<f64>>,
    }

    impl Default for ReceiverSection {
        fn default() -> Self {
            let sample_rate_names = gtk::StringList::new(&[]);
            ReceiverSection {
                run: gtk::Switch::new(),
                sample_rate: gtk::DropDown::new(
                    Some(sample_rate_names.clone()),
                    gtk::Expression::NONE,
                ),
                sample_rate_names,
                sample_rates: RefCell::new(Vec::new()),
                params: ParamGroup::new(),
                on_action: RefCell::new(None),
                syncing: Cell::new(false),
                known_run: Cell::new(None),
                known_rate: Cell::new(None),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ReceiverSection {
        const NAME: &'static str = "HuginReceiverSection";
        type Type = super::ReceiverSection;
        type ParentType = gtk::Box;
    }

    impl ObjectImpl for ReceiverSection {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.set_orientation(gtk::Orientation::Vertical);
            obj.set_spacing(crate::theme::GAP);
            self.run.set_tooltip_text(Some(
                "Whether the receiver is delivering samples to the engine",
            ));
            self.sample_rate.set_tooltip_text(Some(
                "Samples per second from the receiver: the width of the band it covers",
            ));
            obj.append(&row("Streaming", &self.run));
            obj.append(&row("Sample rate", &self.sample_rate));
            obj.append(self.params.widget());

            self.params.on_change(glib::clone!(
                #[weak]
                obj,
                move |id, value| obj
                    .imp()
                    .emit(PanelAction::DeviceParam(id.to_string(), value))
            ));
            self.run.connect_active_notify(glib::clone!(
                #[weak]
                obj,
                move |run| {
                    let imp = obj.imp();
                    let on = run.is_active();
                    if !imp.syncing.get() && imp.known_run.replace(Some(on)) != Some(on) {
                        imp.emit(PanelAction::Run(on));
                    }
                }
            ));
            self.sample_rate.connect_selected_notify(glib::clone!(
                #[weak]
                obj,
                move |dropdown| {
                    let imp = obj.imp();
                    let rate = imp
                        .sample_rates
                        .borrow()
                        .get(dropdown.selected() as usize)
                        .copied();
                    if let Some(rate) = rate
                        && !imp.syncing.get()
                        && imp.known_rate.replace(Some(rate)) != Some(rate)
                    {
                        imp.emit(PanelAction::SampleRate(rate));
                    }
                }
            ));
        }
    }

    impl WidgetImpl for ReceiverSection {}
    impl BoxImpl for ReceiverSection {}

    impl ReceiverSection {
        /// Reports what the user does, but not what `show` sets.
        fn emit(&self, action: PanelAction) {
            if self.syncing.get() {
                return;
            }
            let handler = self.on_action.borrow().clone();
            if let Some(handler) = handler {
                handler(action);
            }
        }
    }
}

glib::wrapper! {
    pub struct ReceiverSection(ObjectSubclass<imp::ReceiverSection>)
        @extends gtk::Box, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

impl ReceiverSection {
    pub fn new() -> ReceiverSection {
        glib::Object::new()
    }

    pub fn on_action(&self, handler: ActionHandler) {
        *self.imp().on_action.borrow_mut() = Some(handler);
    }

    /// Shows the receiver's settings, or that none is open.
    pub fn show(&self, device: Option<&DeviceState>) {
        let imp = self.imp();
        imp.syncing.set(true);

        imp.params
            .update(device.map_or(&[][..], |device| &device.params));
        imp.known_run
            .set(Some(device.is_some_and(|device| device.streaming)));
        imp.known_rate.set(device.map(|device| device.sample_rate));
        imp.run.set_sensitive(device.is_some());
        imp.run
            .set_active(device.is_some_and(|device| device.streaming));

        let rates = device.map_or(Vec::new(), |device| device.sample_rates.clone());
        if *imp.sample_rates.borrow() != rates {
            let labels: Vec<String> = rates
                .iter()
                .map(|rate| format!("{} kS/s", rate / 1e3))
                .collect();
            let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
            imp.sample_rate_names
                .splice(0, imp.sample_rate_names.n_items(), &labels);
            *imp.sample_rates.borrow_mut() = rates;
        }
        imp.sample_rate.set_sensitive(device.is_some());
        let current = device.and_then(|device| {
            imp.sample_rates
                .borrow()
                .iter()
                .position(|&rate| rate == device.sample_rate)
        });
        if let Some(index) = current {
            imp.sample_rate.set_selected(index as u32);
        }

        imp.syncing.set(false);
    }
}

impl Default for ReceiverSection {
    fn default() -> Self {
        ReceiverSection::new()
    }
}
