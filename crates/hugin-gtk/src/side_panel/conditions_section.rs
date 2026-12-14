//! The conditions at the receiver, laid out as instruments are: every
//! value in a place of its own that it keeps, what it is small above it,
//! and colour only for what asks for attention. The sun and the space
//! weather at the top, then where shortwave carries, then every band in
//! order of frequency, green where it is open.
//!
//! The parts are widgets of their own: `TileView` (one instrument),
//! `RangeBar` (where shortwave carries, drawn) and `BandTable` (the bands
//! of a kind). What they show is worked out, without any widget, in
//! `ConditionsModel`; this only lays them out and hands each its part.

mod band_table;
mod chip;
mod level;
mod model;
mod range_bar;
mod tile;
mod tile_view;

use super::panel_action::{ActionHandler, PanelAction};
use band_table::BandTable;
use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use hugin_prop::Report;
use model::ConditionsModel;
use range_bar::RangeBar;
use std::cell::RefCell;
use std::rc::Rc;
use tile_view::TileView;

mod imp {
    use super::*;

    pub struct ConditionsSection {
        /// Said instead of the instruments when there is nothing to show.
        pub(super) message: gtk::Label,
        pub(super) instruments: gtk::Box,
        pub(super) sun: TileView,
        pub(super) storms: TileView,
        pub(super) flux: TileView,
        pub(super) kp: TileView,
        pub(super) carries: TileView,
        pub(super) range: RangeBar,
        pub(super) amateur: BandTable,
        pub(super) broadcast: BandTable,
        /// The small print.
        pub(super) note: gtk::Label,
        /// What is shown: handed out again only when it changes.
        pub(super) shown: RefCell<Option<ConditionsModel>>,
        pub(super) on_action: RefCell<Option<ActionHandler>>,
    }

    impl Default for ConditionsSection {
        fn default() -> Self {
            ConditionsSection {
                message: gtk::Label::new(None),
                instruments: gtk::Box::new(gtk::Orientation::Vertical, 6),
                sun: TileView::new("SUN"),
                storms: TileView::new("STORMS"),
                flux: TileView::new("SOLAR FLUX"),
                kp: TileView::new("KP"),
                carries: TileView::new("CARRIES FAR"),
                range: RangeBar::new(),
                amateur: BandTable::new("AMATEUR BANDS · METRES", 10),
                broadcast: BandTable::new("BROADCAST BANDS · METRES", 7),
                note: gtk::Label::new(None),
                shown: RefCell::new(None),
                on_action: RefCell::new(None),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ConditionsSection {
        const NAME: &'static str = "HuginConditionsSection";
        type Type = super::ConditionsSection;
        type ParentType = gtk::Box;
    }

    impl ObjectImpl for ConditionsSection {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.set_orientation(gtk::Orientation::Vertical);
            obj.set_spacing(8);

            self.message.set_xalign(0.0);
            self.message.set_wrap(true);
            obj.append(&self.message);

            // The sun and the storms, which are words, side by side;
            // under them the numbers.
            let row = |tiles: &[&TileView], even: bool| {
                let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
                row.set_homogeneous(even);
                for tile in tiles {
                    row.append(*tile);
                }
                row
            };
            self.instruments
                .append(&row(&[&self.sun, &self.storms], true));
            self.instruments
                .append(&row(&[&self.flux, &self.kp, &self.carries], false));
            self.range.set_margin_top(2);
            self.instruments.append(&self.range);
            self.amateur.set_margin_top(4);
            self.instruments.append(&self.amateur);
            self.instruments.append(&self.broadcast);
            obj.append(&self.instruments);

            // A click on a band, in either table, asks for that band.
            for table in [&self.amateur, &self.broadcast] {
                table.on_pick(Rc::new(glib::clone!(
                    #[weak]
                    obj,
                    move |lo_hz, hi_hz| {
                        let handler = obj.imp().on_action.borrow().clone();
                        if let Some(handler) = handler {
                            handler(PanelAction::Band { lo_hz, hi_hz });
                        }
                    }
                )));
            }

            self.note.set_xalign(0.0);
            self.note.set_wrap(true);
            self.note.add_css_class("tile-detail");
            obj.append(&self.note);
        }
    }

    impl WidgetImpl for ConditionsSection {}
    impl BoxImpl for ConditionsSection {}
}

glib::wrapper! {
    pub struct ConditionsSection(ObjectSubclass<imp::ConditionsSection>)
        @extends gtk::Box, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

impl ConditionsSection {
    pub fn new() -> ConditionsSection {
        glib::Object::new()
    }

    pub fn on_action(&self, handler: ActionHandler) {
        *self.imp().on_action.borrow_mut() = Some(handler);
    }

    /// Shows the conditions, or without a report how to get one, and why
    /// the space weather is missing or old, if `fetching` says.
    pub fn show(&self, report: Option<&Report>, fetching: &str) {
        let imp = self.imp();
        let model = ConditionsModel::new(report, fetching);
        if imp.shown.borrow().as_ref() == Some(&model) {
            return;
        }
        imp.message.set_text(&model.message);
        imp.message.set_visible(!model.message.is_empty());
        imp.instruments.set_visible(model.message.is_empty());
        imp.sun.show(&model.sun);
        imp.storms.show(&model.storms);
        imp.flux.show(&model.flux);
        imp.kp.show(&model.kp);
        imp.carries.show(&model.carries);
        imp.range.set(model.range);
        imp.range.set_visible(model.range.is_some());
        imp.amateur.show(&model.amateur);
        imp.broadcast.show(&model.broadcast);
        imp.note.set_text(&model.note);
        imp.note.set_visible(!model.note.is_empty());
        imp.shown.replace(Some(model));
    }
}

impl Default for ConditionsSection {
    fn default() -> Self {
        ConditionsSection::new()
    }
}
