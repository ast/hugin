//! Settings of the display: how the engine computes the spectrum, and how
//! this window scales and lays out what it gets.

use super::panel_action::{ActionHandler, PanelAction};
use crate::display_settings::DisplaySettings;
use crate::palette::Palette;
use crate::param_group::{row, row_with_unit};
use crate::style::legend;
use crate::theme::GAP;
use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use hugin_proto::{SpectrumConfig, WindowKind};
use std::cell::{Cell, RefCell};

/// FFT lengths offered.
const FFT_SIZES: [(&str, u32); 5] = [
    ("16k", 1 << 14),
    ("64k", 1 << 16),
    ("256k", 1 << 18),
    ("1M", 1 << 20),
    ("4M", 1 << 22),
];

const WINDOWS: [(&str, WindowKind); 3] = [
    ("Hann", WindowKind::Hann),
    ("Hamming", WindowKind::Hamming),
    ("Blackman-Harris", WindowKind::BlackmanHarris),
];

/// Trace decay speeds offered, in dB per second.
const DECAYS: [(&str, f32); 4] = [
    ("Off", 0.0),
    ("Slow", 10.0),
    ("Medium", 30.0),
    ("Fast", 60.0),
];

/// The entry of `DECAYS` nearest to a decay in dB per second.
fn decay_index(db_per_s: f32) -> u32 {
    let distance = |index: &usize| (DECAYS[*index].1 - db_per_s).abs();
    (0..DECAYS.len())
        .min_by(|a, b| distance(a).total_cmp(&distance(b)))
        .unwrap_or(0) as u32
}

/// A caption over a group of rows.
fn caption(text: &str) -> gtk::Label {
    let label = legend(text);
    label.set_margin_top(GAP);
    label
}

mod imp {
    use super::*;

    pub struct DisplaySection {
        pub(super) fft: gtk::DropDown,
        pub(super) window: gtk::DropDown,
        pub(super) rows_per_s: gtk::SpinButton,
        pub(super) decay: gtk::DropDown,
        pub(super) peak_hold: gtk::Switch,
        pub(super) palette: gtk::DropDown,
        pub(super) reference: gtk::SpinButton,
        pub(super) range: gtk::SpinButton,
        pub(super) waterfall_min: gtk::SpinButton,
        pub(super) waterfall_max: gtk::SpinButton,
        pub(super) split: gtk::Scale,
        pub(super) fit: gtk::Button,
        pub(super) reset: gtk::Button,
        /// What the controls show.
        pub(super) display: Cell<DisplaySettings>,
        pub(super) on_action: RefCell<Option<ActionHandler>>,
        /// Controls are being set by the program, not by the user.
        pub(super) syncing: Cell<bool>,
        /// How the engine computes the spectrum, as last shown or chosen
        /// here. A control reporting what this already says is no news:
        /// GTK may tell of a value the program set only after the program
        /// is done setting it, when it can no longer be told from the
        /// user's doing.
        pub(super) known: Cell<Option<SpectrumConfig>>,
    }

    impl Default for DisplaySection {
        fn default() -> Self {
            type D = DisplaySettings;
            DisplaySection {
                fft: gtk::DropDown::from_strings(&FFT_SIZES.map(|(label, _)| label)),
                window: gtk::DropDown::from_strings(&WINDOWS.map(|(label, _)| label)),
                rows_per_s: gtk::SpinButton::with_range(1.0, 60.0, 1.0),
                decay: gtk::DropDown::from_strings(&DECAYS.map(|(label, _)| label)),
                peak_hold: gtk::Switch::new(),
                palette: gtk::DropDown::from_strings(&Palette::ALL.map(Palette::label)),
                reference: gtk::SpinButton::with_range(D::REF_DB.0 as f64, D::REF_DB.1 as f64, 5.0),
                range: gtk::SpinButton::with_range(
                    D::RANGE_DB.0 as f64,
                    D::RANGE_DB.1 as f64,
                    10.0,
                ),
                waterfall_min: gtk::SpinButton::with_range(
                    D::WATERFALL_DB.0 as f64,
                    D::WATERFALL_DB.1 as f64,
                    5.0,
                ),
                waterfall_max: gtk::SpinButton::with_range(
                    D::WATERFALL_DB.0 as f64,
                    D::WATERFALL_DB.1 as f64,
                    5.0,
                ),
                split: gtk::Scale::with_range(
                    gtk::Orientation::Horizontal,
                    D::SPLIT.0 * 100.0,
                    D::SPLIT.1 * 100.0,
                    5.0,
                ),
                fit: gtk::Button::with_label("Fit to signal"),
                reset: gtk::Button::with_label("Reset"),
                display: Cell::new(DisplaySettings::default()),
                on_action: RefCell::new(None),
                syncing: Cell::new(false),
                known: Cell::new(None),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for DisplaySection {
        const NAME: &'static str = "HuginDisplaySection";
        type Type = super::DisplaySection;
        type ParentType = gtk::Box;
    }

    impl ObjectImpl for DisplaySection {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.set_orientation(gtk::Orientation::Vertical);
            obj.set_spacing(GAP);

            self.fft.set_tooltip_text(Some(
                "FFT length: longer shows finer frequency detail but blurs short signals in time",
            ));
            self.window.set_tooltip_text(Some(
                "Hann is sharpest; Blackman-Harris hides less next to strong signals",
            ));
            self.rows_per_s
                .set_tooltip_text(Some("Spectrum rows per second: the speed of the waterfall"));
            self.decay
                .set_tooltip_text(Some("How fast the trace falls after a signal disappears"));
            self.reference.set_tooltip_text(Some(
                "Level at the top of the spectrum plot. Also set by dragging the level labels \
                 on the display.",
            ));
            self.range.set_tooltip_text(Some(
                "Height of the spectrum plot in dB. Also set by scrolling over the level labels \
                 on the display.",
            ));
            self.waterfall_min
                .set_tooltip_text(Some("Level drawn in the darkest waterfall colour"));
            self.waterfall_max
                .set_tooltip_text(Some("Level drawn in the brightest waterfall colour"));
            self.split.set_draw_value(false);
            self.split.set_tooltip_text(Some(
                "Share of the display taken by the spectrum plot. Also set by dragging the line \
                 between plot and waterfall.",
            ));
            self.fit.set_tooltip_text(Some(
                "Set the spectrum and waterfall levels once from what is being received now",
            ));
            self.reset.set_tooltip_text(Some(
                "Back to the layout the program starts with, with levels fitted to the signal",
            ));
            self.fit.set_hexpand(true);
            self.reset.set_hexpand(true);
            let buttons = gtk::Box::new(gtk::Orientation::Horizontal, GAP);
            buttons.set_margin_top(GAP);
            buttons.append(&self.fit);
            buttons.append(&self.reset);

            obj.append(&row("FFT length", &self.fft));
            obj.append(&row("Window", &self.window));
            obj.append(&row("Rows per second", &self.rows_per_s));
            obj.append(&caption("Spectrum"));
            obj.append(&row_with_unit(
                "Reference level",
                Some("dBFS"),
                &self.reference,
            ));
            obj.append(&row_with_unit("Range", Some("dB"), &self.range));
            obj.append(&row("Trace decay", &self.decay));
            obj.append(&row("Peak hold", &self.peak_hold));
            obj.append(&caption("Waterfall"));
            obj.append(&row_with_unit("Weakest", Some("dBFS"), &self.waterfall_min));
            obj.append(&row_with_unit(
                "Strongest",
                Some("dBFS"),
                &self.waterfall_max,
            ));
            obj.append(&row("Colours", &self.palette));
            obj.append(&caption("Layout"));
            obj.append(&row("Spectrum height", &self.split));
            obj.append(&buttons);

            self.fft.connect_selected_notify(glib::clone!(
                #[weak]
                obj,
                move |dropdown| {
                    if let Some((_, size)) = FFT_SIZES.get(dropdown.selected() as usize) {
                        let imp = obj.imp();
                        if imp.is_news(
                            |known| known.fft_size == *size,
                            |known| known.fft_size = *size,
                        ) {
                            imp.emit(PanelAction::FftSize(*size));
                        }
                    }
                }
            ));
            self.window.connect_selected_notify(glib::clone!(
                #[weak]
                obj,
                move |dropdown| {
                    if let Some((_, window)) = WINDOWS.get(dropdown.selected() as usize) {
                        let imp = obj.imp();
                        if imp.is_news(
                            |known| known.window == *window,
                            |known| known.window = *window,
                        ) {
                            imp.emit(PanelAction::Window(*window));
                        }
                    }
                }
            ));
            self.rows_per_s.connect_value_changed(glib::clone!(
                #[weak]
                obj,
                move |spin| {
                    let imp = obj.imp();
                    let rows = spin.value() as f32;
                    if imp.is_news(
                        |known| known.rows_per_s == rows,
                        |known| known.rows_per_s = rows,
                    ) {
                        imp.emit(PanelAction::RowsPerSecond(rows));
                    }
                }
            ));

            // Every display control reports the whole of the settings.
            let changed = glib::clone!(
                #[weak]
                obj,
                move || obj.imp().display_changed()
            );
            for spin in [
                &self.reference,
                &self.range,
                &self.waterfall_min,
                &self.waterfall_max,
            ] {
                let changed = changed.clone();
                spin.connect_value_changed(move |_| changed());
            }
            let decay_changed = changed.clone();
            self.decay.connect_selected_notify(move |_| decay_changed());
            let palette_changed = changed.clone();
            self.palette
                .connect_selected_notify(move |_| palette_changed());
            let hold_changed = changed.clone();
            self.peak_hold
                .connect_active_notify(move |_| hold_changed());
            self.peak_hold.set_tooltip_text(Some(
                "A second, fainter curve keeps the strongest level each frequency has had. \
                 It starts afresh when the view is moved or zoomed.",
            ));
            self.palette.set_tooltip_text(Some(
                "The colours the waterfall runs through, weakest to strongest",
            ));
            self.split.connect_value_changed(move |_| changed());

            self.fit.connect_clicked(glib::clone!(
                #[weak]
                obj,
                move |_| obj.imp().emit(PanelAction::FitLevels)
            ));
            self.reset.connect_clicked(glib::clone!(
                #[weak]
                obj,
                move |_| obj.imp().emit(PanelAction::ResetDisplay)
            ));
        }
    }

    impl WidgetImpl for DisplaySection {}
    impl BoxImpl for DisplaySection {}

    impl DisplaySection {
        /// Reports what the user does, but not what the program sets.
        pub(super) fn emit(&self, action: PanelAction) {
            if self.syncing.get() {
                return;
            }
            let handler = self.on_action.borrow().clone();
            if let Some(handler) = handler {
                handler(action);
            }
        }

        /// Whether a control reports something other than what is known,
        /// by `same`; if so it is known from now on, by `note`. Nothing is
        /// news while the program is setting the controls.
        pub(super) fn is_news(
            &self,
            same: impl FnOnce(&SpectrumConfig) -> bool,
            note: impl FnOnce(&mut SpectrumConfig),
        ) -> bool {
            if self.syncing.get() {
                return false;
            }
            let mut known = self.known.get();
            if known.as_ref().is_some_and(same) {
                return false;
            }
            if let Some(known) = known.as_mut() {
                note(known);
            }
            self.known.set(known);
            true
        }

        /// The user moved one of the scale or layout controls.
        fn display_changed(&self) {
            if self.syncing.get() {
                return;
            }
            let shown = self.display.get();
            let mut display = DisplaySettings {
                spectrum_ref_db: self.reference.value() as f32,
                spectrum_range_db: self.range.value() as f32,
                waterfall_min_db: self.waterfall_min.value() as f32,
                waterfall_max_db: self.waterfall_max.value() as f32,
                split: self.split.value() / 100.0,
                // The list shows the nearest of its speeds. A speed set
                // some other way that is none of them stays as it is until
                // the list itself is moved.
                decay_db_per_s: match DECAYS.get(self.decay.selected() as usize) {
                    Some((_, decay))
                        if self.decay.selected() != decay_index(shown.decay_db_per_s) =>
                    {
                        *decay
                    }
                    _ => shown.decay_db_per_s,
                },
                palette: Palette::ALL
                    .get(self.palette.selected() as usize)
                    .copied()
                    .unwrap_or(shown.palette),
                peak_hold: self.peak_hold.is_active(),
            };
            // Raising the weakest waterfall level past the strongest pushes
            // the strongest up, and the other way round.
            if display.waterfall_max_db != shown.waterfall_max_db {
                display.waterfall_min_db = display
                    .waterfall_min_db
                    .min(display.waterfall_max_db - DisplaySettings::WATERFALL_GAP_DB);
            }
            let display = display.normalized();
            self.obj().show_display(display);
            self.emit(PanelAction::Display(display));
        }
    }
}

glib::wrapper! {
    pub struct DisplaySection(ObjectSubclass<imp::DisplaySection>)
        @extends gtk::Box, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

impl DisplaySection {
    pub fn new() -> DisplaySection {
        glib::Object::new()
    }

    pub fn on_action(&self, handler: ActionHandler) {
        *self.imp().on_action.borrow_mut() = Some(handler);
    }

    /// Shows how the engine computes the spectrum.
    pub fn show_spectrum(&self, spectrum: &SpectrumConfig) {
        let imp = self.imp();
        imp.syncing.set(true);
        imp.known.set(Some(*spectrum));
        if let Some(index) = FFT_SIZES
            .iter()
            .position(|&(_, size)| size == spectrum.fft_size)
        {
            imp.fft.set_selected(index as u32);
        }
        if let Some(index) = WINDOWS
            .iter()
            .position(|&(_, window)| window == spectrum.window)
        {
            imp.window.set_selected(index as u32);
        }
        imp.rows_per_s.set_value(spectrum.rows_per_s as f64);
        imp.syncing.set(false);
    }

    /// Shows the scales and layout in use.
    pub fn show_display(&self, display: DisplaySettings) {
        let imp = self.imp();
        let was = imp.syncing.replace(true);
        imp.display.set(display);
        imp.reference.set_value(display.spectrum_ref_db as f64);
        imp.range.set_value(display.spectrum_range_db as f64);
        imp.waterfall_min.set_value(display.waterfall_min_db as f64);
        imp.waterfall_max.set_value(display.waterfall_max_db as f64);
        imp.split.set_value(display.split * 100.0);
        imp.decay.set_selected(decay_index(display.decay_db_per_s));
        imp.peak_hold.set_active(display.peak_hold);
        let palette = Palette::ALL
            .iter()
            .position(|palette| *palette == display.palette);
        imp.palette.set_selected(palette.unwrap_or(0) as u32);
        imp.syncing.set(was);
    }
}

impl Default for DisplaySection {
    fn default() -> Self {
        DisplaySection::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decay_choices() {
        assert_eq!(decay_index(0.0), 0);
        assert_eq!(decay_index(30.0), 2);
        // A value from the settings file that is not on the list.
        assert_eq!(decay_index(45.5), 3);
        assert_eq!(decay_index(1000.0), 3);
    }
}
