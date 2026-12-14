//! One instrument of the conditions panel: what it is, small; its value,
//! large; and a line of detail. The value takes a colour only when it
//! asks for attention.

use super::level::Level;
use super::tile::Tile;
use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct TileView {
        pub(super) caption: gtk::Label,
        pub(super) value: gtk::Label,
        pub(super) detail: gtk::Label,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for TileView {
        const NAME: &'static str = "HuginTileView";
        type Type = super::TileView;
        type ParentType = gtk::Box;
    }

    impl ObjectImpl for TileView {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.set_orientation(gtk::Orientation::Vertical);
            obj.set_hexpand(true);
            obj.add_css_class("tile");
            for (label, class) in [
                (&self.caption, "tile-caption"),
                (&self.value, "tile-value"),
                (&self.detail, "tile-detail"),
            ] {
                label.set_xalign(0.0);
                label.add_css_class(class);
                label.set_ellipsize(gtk::pango::EllipsizeMode::End);
                obj.append(label);
            }
        }
    }

    impl WidgetImpl for TileView {}
    impl BoxImpl for TileView {}
}

glib::wrapper! {
    pub struct TileView(ObjectSubclass<imp::TileView>)
        @extends gtk::Box, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

impl TileView {
    /// An instrument called `caption`.
    pub fn new(caption: &str) -> TileView {
        let tile: TileView = glib::Object::new();
        tile.imp().caption.set_text(caption);
        tile
    }

    pub fn show(&self, tile: &Tile) {
        let imp = self.imp();
        imp.value.set_text(&tile.value);
        imp.detail.set_text(&tile.detail);
        imp.detail.set_visible(!tile.detail.is_empty());
        for (level, class) in [
            (Level::Caution, "level-caution"),
            (Level::Warning, "level-warning"),
            (Level::Off, "level-off"),
        ] {
            if tile.level == level {
                imp.value.add_css_class(class);
            } else {
                imp.value.remove_css_class(class);
            }
        }
    }
}

impl Default for TileView {
    fn default() -> Self {
        TileView::new("")
    }
}
