//! Controls built from parameter descriptions.
//!
//! The engine describes the settings of a receiver or a demodulator as data
//! (`ParamDesc`); this turns such a list into rows of labelled controls. The
//! interface needs no knowledge of what the settings are, so a new receiver
//! backend or plugin gets its panel for free.

use crate::theme::{CONTROL_WIDTH, GAP};
use gtk::prelude::*;
use hugin_types::{ParamDesc, ParamKind, ParamValue};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Called with the id of a setting and the value the user chose.
type ChangeHandler = Rc<dyn Fn(&str, ParamValue)>;

/// Puts an engine value into a control.
type Setter = Box<dyn Fn(&ParamValue)>;

pub struct ParamGroup {
    container: gtk::Box,
    /// What the rows were built for; a different list rebuilds them.
    built_for: RefCell<Vec<ParamDesc>>,
    setters: RefCell<Vec<Setter>>,
    on_change: RefCell<Option<ChangeHandler>>,
    /// Controls are being set from engine state, not by the user.
    syncing: Rc<Cell<bool>>,
}

/// A row with the name of a setting on the left and its control on the right.
pub fn row(label: &str, control: &impl IsA<gtk::Widget>) -> gtk::Box {
    row_with_unit(label, None, control)
}

/// A row with the name of a setting on the left, then what its value is
/// in, small, and its control on the right. The controls of all rows are
/// equally wide, so they stand in a column; a switch keeps its size and
/// stands at the column's right edge.
pub fn row_with_unit(label: &str, unit: Option<&str>, control: &impl IsA<gtk::Widget>) -> gtk::Box {
    let name = gtk::Label::new(Some(label));
    name.set_xalign(0.0);
    name.set_ellipsize(gtk::pango::EllipsizeMode::End);
    control.set_valign(gtk::Align::Center);
    control.set_halign(gtk::Align::End);
    if !control.is::<gtk::Switch>() {
        control.set_width_request(CONTROL_WIDTH);
    }
    let row = gtk::Box::new(gtk::Orientation::Horizontal, GAP);
    row.append(&name);
    let unit = gtk::Label::new(unit);
    unit.set_xalign(0.0);
    unit.set_hexpand(true);
    unit.add_css_class("unit");
    row.append(&unit);
    row.append(control);
    row
}

/// Decimals needed to show multiples of `step`.
fn decimals(step: f64) -> u32 {
    if step >= 1.0 || step <= 0.0 {
        0
    } else {
        (-step.log10()).ceil().clamp(0.0, 6.0) as u32
    }
}

impl ParamGroup {
    pub fn new() -> Rc<ParamGroup> {
        Rc::new(ParamGroup {
            container: gtk::Box::new(gtk::Orientation::Vertical, GAP),
            built_for: RefCell::new(Vec::new()),
            setters: RefCell::new(Vec::new()),
            on_change: RefCell::new(None),
            syncing: Rc::new(Cell::new(false)),
        })
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.container
    }

    pub fn on_change(&self, handler: impl Fn(&str, ParamValue) + 'static) {
        *self.on_change.borrow_mut() = Some(Rc::new(handler));
    }

    /// Shows these settings with these values.
    pub fn update(self: &Rc<Self>, params: &[(ParamDesc, ParamValue)]) {
        let descs: Vec<ParamDesc> = params.iter().map(|(desc, _)| desc.clone()).collect();
        if *self.built_for.borrow() != descs {
            self.rebuild(&descs);
        }
        self.syncing.set(true);
        for (setter, (_, value)) in self.setters.borrow().iter().zip(params) {
            setter(value);
        }
        self.syncing.set(false);
    }

    fn rebuild(self: &Rc<Self>, descs: &[ParamDesc]) {
        while let Some(child) = self.container.first_child() {
            self.container.remove(&child);
        }
        let mut setters = Vec::new();
        for desc in descs {
            let (control, setter) = self.control(desc);
            control.set_sensitive(!desc.flags.read_only);
            self.container
                .append(&row_with_unit(&desc.label, desc.unit.as_deref(), &control));
            setters.push(setter);
        }
        if descs.is_empty() {
            let none = gtk::Label::new(Some("Nothing to set"));
            none.set_xalign(0.0);
            none.add_css_class("dim-label");
            self.container.append(&none);
        }
        *self.setters.borrow_mut() = setters;
        *self.built_for.borrow_mut() = descs.to_vec();
    }

    /// Reports a change made by the user, but not one made by `update`.
    fn emitter(self: &Rc<Self>, id: &str) -> impl Fn(ParamValue) + 'static {
        let group = Rc::downgrade(self);
        let id = id.to_string();
        move |value| {
            let Some(group) = group.upgrade() else { return };
            if group.syncing.get() {
                return;
            }
            let handler = group.on_change.borrow().clone();
            if let Some(handler) = handler {
                handler(&id, value);
            }
        }
    }

    fn control(self: &Rc<Self>, desc: &ParamDesc) -> (gtk::Widget, Setter) {
        let emit = self.emitter(&desc.id);
        match &desc.kind {
            ParamKind::Bool => {
                let switch = gtk::Switch::new();
                switch.connect_active_notify(move |switch| {
                    emit(ParamValue::Bool(switch.is_active()))
                });
                let target = switch.clone();
                let setter: Setter = Box::new(move |value| {
                    if let Some(on) = value.as_bool() {
                        target.set_active(on);
                    }
                });
                (switch.upcast(), setter)
            }
            ParamKind::Int { min, max, step } => {
                let spin =
                    gtk::SpinButton::with_range(*min as f64, *max as f64, (*step).max(1) as f64);
                spin.connect_value_changed(move |spin| {
                    emit(ParamValue::Int(spin.value().round() as i64))
                });
                let target = spin.clone();
                let setter: Setter = Box::new(move |value| {
                    if let Some(number) = value.as_float() {
                        target.set_value(number);
                    }
                });
                (spin.upcast(), setter)
            }
            ParamKind::Float { min, max, step, .. } => {
                let step = if *step > 0.0 {
                    *step
                } else {
                    (max - min) / 100.0
                };
                let spin = gtk::SpinButton::with_range(*min, *max, step);
                spin.set_digits(decimals(step));
                spin.connect_value_changed(move |spin| emit(ParamValue::Float(spin.value())));
                let target = spin.clone();
                let setter: Setter = Box::new(move |value| {
                    if let Some(number) = value.as_float() {
                        target.set_value(number);
                    }
                });
                (spin.upcast(), setter)
            }
            ParamKind::Enum { options } => {
                let labels: Vec<&str> = options.iter().map(|(_, label)| label.as_str()).collect();
                let dropdown = gtk::DropDown::from_strings(&labels);
                let values: Vec<String> = options.iter().map(|(value, _)| value.clone()).collect();
                let chosen = values.clone();
                dropdown.connect_selected_notify(move |dropdown| {
                    if let Some(value) = chosen.get(dropdown.selected() as usize) {
                        emit(ParamValue::Str(value.clone()));
                    }
                });
                let target = dropdown.clone();
                let setter: Setter = Box::new(move |value| {
                    let index = value
                        .as_str()
                        .and_then(|v| values.iter().position(|o| o == v));
                    if let Some(index) = index {
                        target.set_selected(index as u32);
                    }
                });
                (dropdown.upcast(), setter)
            }
            ParamKind::Text { max_len } => {
                let entry = gtk::Entry::new();
                entry.set_max_length(*max_len as i32);
                entry
                    .connect_activate(move |entry| emit(ParamValue::Str(entry.text().to_string())));
                let target = entry.clone();
                let setter: Setter = Box::new(move |value| {
                    if let Some(text) = value.as_str()
                        && !target.has_focus()
                    {
                        target.set_text(text);
                    }
                });
                (entry.upcast(), setter)
            }
            ParamKind::Action => {
                let button = gtk::Button::with_label(&desc.label);
                button.connect_clicked(move |_| emit(ParamValue::Bool(true)));
                (button.upcast(), Box::new(|_| {}))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decimals_follow_the_step() {
        assert_eq!(decimals(100.0), 0);
        assert_eq!(decimals(1.0), 0);
        assert_eq!(decimals(0.5), 1);
        assert_eq!(decimals(0.01), 2);
        assert_eq!(decimals(0.0), 0);
    }
}
