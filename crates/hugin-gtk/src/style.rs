//! The program's own styles, for what GTK's theme has no class for.

use gtk::gdk;

/// The conditions are shown as instruments are: a value has its place and
/// does not move, what it is stands small above it, and colour is kept
/// for what it means: green for go, amber for caution, red for a
/// warning, and dim for what is not there.
const CSS: &str = r#"
.tile {
    background: alpha(currentColor, 0.06);
    border-radius: 6px;
    padding: 5px 8px;
}
.tile-caption {
    font-size: 0.70em;
    font-weight: 600;
    letter-spacing: 0.07em;
    opacity: 0.55;
}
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
.level-caution { color: #f9d84a; }
.level-warning { color: #ff7b63; }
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
.band-good { background: alpha(#33d17a, 0.30); color: #a5f3b7; }
.band-fair { background: alpha(#f6d32d, 0.24); color: #f9e779; }
.band-closed { background: alpha(currentColor, 0.05); color: alpha(currentColor, 0.38); }
"#;

/// Makes the styles known to everything on the display.
pub fn install() {
    let Some(display) = gdk::Display::default() else {
        return;
    };
    let provider = gtk::CssProvider::new();
    provider.load_from_string(CSS);
    gtk::style_context_add_provider_for_display(
        &display,
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
}
