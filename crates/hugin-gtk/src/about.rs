//! What the program is, and whose data it shows.

use gtk::prelude::*;
use gtk::{gdk, glib};

/// The program's icon, for where no icon theme has it: the drawing in
/// `data/se.hugin.Gtk.svg` as a picture GTK reads without help
/// (`rsvg-convert -w 256 -h 256`).
const ICON: &[u8] = include_bytes!("../data/se.hugin.Gtk.png");

/// Shows the window over `parent`, and returns it.
pub fn show(parent: &impl IsA<gtk::Window>) -> gtk::Window {
    let about = gtk::AboutDialog::builder()
        .transient_for(parent)
        .modal(true)
        .program_name("Hugin")
        .version(env!("CARGO_PKG_VERSION"))
        .comments(
            "Spectrum, waterfall and sound from a Hugin engine, which does \
             all the signal processing and may run on another machine.",
        )
        .build();
    about.add_credit_section(
        "Broadcast schedules",
        &["EiBi, by Eike Bierwirth http://www.eibispace.de"],
    );
    about.add_credit_section(
        "Space weather",
        &["NOAA Space Weather Prediction Center https://www.swpc.noaa.gov"],
    );
    if let Ok(logo) = gdk::Texture::from_bytes(&glib::Bytes::from_static(ICON)) {
        about.set_logo(Some(&logo));
    }
    about.present();
    about.upcast()
}
