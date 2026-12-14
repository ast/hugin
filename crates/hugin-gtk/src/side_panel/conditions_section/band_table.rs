//! The bands of one kind as a table of chips in order of frequency, each
//! band in the place it always has, coloured by how it is likely to
//! carry: what is open is seen without reading. A chip is a button: a
//! click on it asks for that band.

use super::chip::Chip;
use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use hugin_prop::Rating;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Told the edges, in Hz, of the band that was clicked.
pub type PickHandler = Rc<dyn Fn(f64, f64)>;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct BandTable {
        pub(super) caption: gtk::Label,
        pub(super) grid: gtk::Grid,
        /// Bands in a row.
        pub(super) columns: Cell<i32>,
        /// What is shown: built again only when it changes.
        pub(super) shown: RefCell<Vec<Chip>>,
        pub(super) on_pick: RefCell<Option<PickHandler>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for BandTable {
        const NAME: &'static str = "HuginBandTable";
        type Type = super::BandTable;
        type ParentType = gtk::Box;
    }

    impl ObjectImpl for BandTable {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.set_orientation(gtk::Orientation::Vertical);
            obj.set_spacing(4);
            self.caption.set_xalign(0.0);
            self.caption.add_css_class("tile-caption");
            self.grid.set_column_homogeneous(true);
            self.grid.set_column_spacing(3);
            self.grid.set_row_spacing(3);
            obj.append(&self.caption);
            obj.append(&self.grid);
        }
    }

    impl WidgetImpl for BandTable {}
    impl BoxImpl for BandTable {}
}

glib::wrapper! {
    pub struct BandTable(ObjectSubclass<imp::BandTable>)
        @extends gtk::Box, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

impl BandTable {
    /// A table called `caption`, with so many bands in a row.
    pub fn new(caption: &str, columns: i32) -> BandTable {
        let table: BandTable = glib::Object::new();
        table.imp().caption.set_text(caption);
        table.imp().columns.set(columns.max(1));
        table
    }

    /// Sets who is told when a band is clicked.
    pub fn on_pick(&self, handler: PickHandler) {
        *self.imp().on_pick.borrow_mut() = Some(handler);
    }

    /// Shows the bands, lowest first. Without any, the table is not shown.
    pub fn show(&self, chips: &[Chip]) {
        let imp = self.imp();
        self.set_visible(!chips.is_empty());
        if *imp.shown.borrow() == chips {
            return;
        }
        while let Some(child) = imp.grid.first_child() {
            imp.grid.remove(&child);
        }
        let columns = imp.columns.get().max(1);
        for (index, chip) in chips.iter().enumerate() {
            let button = gtk::Button::with_label(&chip.label);
            button.add_css_class("flat");
            button.add_css_class("band-chip");
            button.add_css_class(match chip.rating {
                Rating::Good => "band-good",
                Rating::Fair => "band-fair",
                Rating::Closed => "band-closed",
            });
            button.set_tooltip_text(Some(&chip.about));
            // The display keeps the keyboard, for its keys.
            button.set_focus_on_click(false);
            let (lo_hz, hi_hz) = (chip.lo_hz, chip.hi_hz);
            button.connect_clicked(glib::clone!(
                #[weak(rename_to = table)]
                self,
                move |_| {
                    let handler = table.imp().on_pick.borrow().clone();
                    if let Some(handler) = handler {
                        handler(lo_hz, hi_hz);
                    }
                }
            ));
            let index = index as i32;
            imp.grid
                .attach(&button, index % columns, index / columns, 1, 1);
        }
        imp.shown.replace(chips.to_vec());
    }
}

impl Default for BandTable {
    fn default() -> Self {
        BandTable::new("", 1)
    }
}
