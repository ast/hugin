//! The program's own styles, for what GTK's theme has no class for.

use crate::theme::{CAUTION, FOCUS, GOOD, OVERLAY_BG, WARNING};
use gtk::gdk;
use gtk::prelude::*;

/// The conditions are shown as instruments are: a value has its place and
/// does not move, what it is stands small above it, and colour is kept
/// for what it means: green for go, amber for caution, red for a
/// warning, and dim for what is not there. The colours are the theme's,
/// under names the rules below use.
const CSS: &str = r#"
.tile {
    background: alpha(currentColor, 0.06);
    border-radius: 6px;
    padding: 5px 8px;
}
.legend {
    font-size: 0.70em;
    font-weight: 600;
    letter-spacing: 0.07em;
    text-transform: uppercase;
    opacity: 0.55;
}
.unit { font-size: 0.86em; opacity: 0.55; }
.tile-value {
    font-size: 1.3em;
    font-weight: 600;
    font-feature-settings: "tnum";
}
.tile-detail {
    font-size: 0.80em;
    opacity: 0.70;
    font-feature-settings: "tnum";
}
.level-caution { color: mix(@hugin_caution, white, 0.15); }
.level-warning { color: @hugin_warning; }
.level-off { opacity: 0.45; }

.band-chip {
    border-radius: 4px;
    padding: 2px 0;
    font-size: 0.86em;
    font-weight: 600;
    font-feature-settings: "tnum";
}
/* A chip is a button, without a button's bulk. */
button.band-chip {
    min-height: 0;
    min-width: 0;
    padding: 2px 0;
}
button.band-chip:hover { box-shadow: inset 0 0 0 1px alpha(currentColor, 0.55); }
.band-good { background: alpha(@hugin_good, 0.30); color: mix(@hugin_good, white, 0.55); }
.band-fair { background: alpha(@hugin_caution, 0.24); color: mix(@hugin_caution, white, 0.40); }
.band-closed { background: alpha(currentColor, 0.05); color: alpha(currentColor, 0.38); }
"#;

/// The display says when the keys bound to it act: a thin frame while it
/// has the keyboard.
const DISPLAY_CSS: &str = r#"
.display:focus {
    outline: 1px solid alpha(@hugin_focus, 0.65);
    outline-offset: -1px;
}
"#;

/// The line at the bottom: figures that keep their place, and colour
/// only for what is wrong.
const STATUS_CSS: &str = r#"
.status { font-size: 0.92em; font-feature-settings: "tnum"; }
.status-caution { color: mix(@hugin_caution, white, 0.15); }
.status-fault { color: @hugin_warning; font-weight: 600; }
"#;

/// A key as the shortcuts window shows it, and what is said over the
/// display when it has nothing to show.
const WINDOWS_CSS: &str = r#"
.key {
    font-family: monospace;
    font-size: 0.88em;
    padding: 1px 7px;
    border-radius: 5px;
    background: alpha(currentColor, 0.08);
    border: 1px solid alpha(currentColor, 0.20);
}
.notice {
    background: alpha(@hugin_overlay, 0.92);
    border: 1px solid alpha(currentColor, 0.14);
    border-radius: 10px;
    padding: 18px 26px;
}
.notice-title { font-size: 1.25em; font-weight: 600; }
.notice-detail { opacity: 0.70; }
"#;

/// The style sheet: the theme's colours by name, then the rules.
fn css() -> String {
    let names: String = [
        ("hugin_good", GOOD),
        ("hugin_caution", CAUTION),
        ("hugin_warning", WARNING),
        ("hugin_focus", FOCUS),
        ("hugin_overlay", OVERLAY_BG),
    ]
    .iter()
    .map(|(name, color)| format!("@define-color {name} {};\n", color.css()))
    .collect();
    names + CSS + DISPLAY_CSS + STATUS_CSS + WINDOWS_CSS
}

/// What a value or a group of controls is, small above it: the same
/// wherever it stands. Written as a word; the style sets it in capitals.
pub fn legend(text: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.set_xalign(0.0);
    label.add_css_class("legend");
    label
}

/// Makes the styles known to everything on the display.
pub fn install() {
    let Some(display) = gdk::Display::default() else {
        return;
    };
    let provider = gtk::CssProvider::new();
    provider.load_from_string(&css());
    gtk::style_context_add_provider_for_display(
        &display,
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
}
