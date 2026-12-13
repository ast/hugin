//! A frequency shown digit by digit, where every digit can be changed on
//! its own: scroll over it, click its upper half to raise it or its lower
//! half to lower it. Typing a number and pressing Enter sets the whole
//! frequency in MHz.
//!
//! Like the scales, this widget emits GTK render nodes; nothing is painted
//! on the CPU.

use gtk::glib;
use gtk::subclass::prelude::*;
use gtk::{gdk, graphene, pango, prelude::*};
use std::cell::{Cell, RefCell};

/// Digits shown: up to 9.999 999 999 GHz.
pub const DIGITS: usize = 10;

const MAX_HZ: u64 = 9_999_999_999;

const FONT_FAMILY: &str = "JetBrains Mono, JetBrainsMono Nerd Font Mono, monospace";

/// Where the digits and the separators between groups of three sit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DigitLayout {
    pub digit_width: f64,
    pub separator_width: f64,
}

impl DigitLayout {
    /// Separators before the digits for 10^8, 10^5 and 10^2 Hz, counting
    /// from the left with the 10^9 digit first.
    fn separators_before(index: usize) -> usize {
        index.div_ceil(3)
    }

    /// Left edge of the digit at `index`, 0 being the leftmost (10^9 Hz).
    pub fn x_of(&self, index: usize) -> f64 {
        index as f64 * self.digit_width
            + Self::separators_before(index) as f64 * self.separator_width
    }

    pub fn width(&self) -> f64 {
        self.x_of(DIGITS - 1) + self.digit_width
    }

    /// The digit under horizontal position `x`, if any.
    pub fn digit_at(&self, x: f64) -> Option<usize> {
        (0..DIGITS).find(|&index| {
            let left = self.x_of(index);
            x >= left && x < left + self.digit_width
        })
    }

    /// What one step of the digit at `index` is worth, in Hz.
    pub fn place_value(index: usize) -> u64 {
        10u64.pow((DIGITS - 1 - index) as u32)
    }
}

/// `hz` changed by `steps` of `place` Hz, kept within what can be shown.
pub fn step(hz: u64, steps: i64, place: u64) -> u64 {
    let changed = hz as i128 + steps as i128 * place as i128;
    changed.clamp(0, MAX_HZ as i128) as u64
}

/// `hz` with every digit below `place` set to zero.
pub fn zero_below(hz: u64, place: u64) -> u64 {
    hz / place * place
}

/// A typed frequency in MHz, as Hz. Accepts a decimal comma.
pub fn parse_mhz(text: &str) -> Option<u64> {
    let mhz: f64 = text.trim().replace(',', ".").parse().ok()?;
    let hz = (mhz * 1e6).round();
    (hz.is_finite() && (0.0..=MAX_HZ as f64).contains(&hz)).then_some(hz as u64)
}

/// Called with the frequency in Hz the user asks for.
type ChangeHandler = Box<dyn Fn(f64)>;

mod imp {
    use super::*;

    pub struct FrequencyDisplay {
        pub(super) hz: Cell<u64>,
        /// The value is a placeholder, not a tuned frequency.
        pub(super) dimmed: Cell<bool>,
        /// Something is wrong with this frequency; drawn in amber.
        pub(super) warning: Cell<bool>,
        /// Text size relative to the interface font.
        pub(super) scale: Cell<f64>,
        pub(super) on_change: RefCell<Option<ChangeHandler>>,
        hover: Cell<Option<usize>>,
        /// What has been typed so far, while a number is being entered.
        entry: RefCell<Option<String>>,
        /// Scrolling not yet turned into steps.
        scroll: Cell<f64>,
        /// Digit positions, line height and baseline.
        metrics: Cell<Option<(DigitLayout, f64, f64)>>,
    }

    impl Default for FrequencyDisplay {
        fn default() -> Self {
            FrequencyDisplay {
                hz: Cell::new(0),
                dimmed: Cell::new(false),
                warning: Cell::new(false),
                scale: Cell::new(1.0),
                on_change: RefCell::new(None),
                hover: Cell::new(None),
                entry: RefCell::new(None),
                scroll: Cell::new(0.0),
                metrics: Cell::new(None),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for FrequencyDisplay {
        const NAME: &'static str = "HuginFrequencyDisplay";
        type Type = super::FrequencyDisplay;
        type ParentType = gtk::Widget;
    }

    impl FrequencyDisplay {
        fn layout_for(&self, text: &str) -> pango::Layout {
            let layout = self.obj().create_pango_layout(Some(text));
            let attributes = pango::AttrList::new();
            attributes.insert(pango::AttrFloat::new_scale(self.scale.get()));
            attributes.insert(pango::AttrInt::new_weight(pango::Weight::Medium));
            // A typeface made for reading digits apart, with a fixed-width
            // fallback where it is not installed.
            attributes.insert(pango::AttrString::new_family(FONT_FAMILY));
            // Digits of equal width, so the number does not jitter, and a
            // plain zero: the slashed one clutters a row of leading zeros.
            attributes.insert(pango::AttrFontFeatures::new("tnum=1, zero=0"));
            layout.set_attributes(Some(&attributes));
            layout
        }

        /// Digit positions, the height of a line of digits, and the
        /// distance from its top to the baseline.
        pub(super) fn metrics(&self) -> (DigitLayout, f64, f64) {
            if let Some(metrics) = self.metrics.get() {
                return metrics;
            }
            let sample = self.layout_for("0");
            let (width, height) = sample.pixel_size();
            let baseline = sample.baseline() as f64 / pango::SCALE as f64;
            let digit_width = width as f64 + 2.0;
            let layout = DigitLayout {
                digit_width,
                separator_width: (digit_width * 0.4).round(),
            };
            let metrics = (layout, height as f64, baseline);
            self.metrics.set(Some(metrics));
            metrics
        }

        /// Reports a new value to the owner, who decides what is shown.
        fn request(&self, hz: u64) {
            if let Some(on_change) = self.on_change.borrow().as_ref() {
                on_change(hz as f64);
            }
        }

        fn change_digit(&self, index: usize, steps: i64) {
            self.request(step(self.hz.get(), steps, DigitLayout::place_value(index)));
        }

        fn text(&self, snapshot: &gtk::Snapshot, x: f64, text: &str, color: &gdk::RGBA) {
            snapshot.save();
            snapshot.translate(&graphene::Point::new(x.round() as f32, 0.0));
            snapshot.append_layout(&self.layout_for(text), color);
            snapshot.restore();
        }
    }

    impl ObjectImpl for FrequencyDisplay {
        fn constructed(&self) {
            self.parent_constructed();
            let widget = self.obj();
            widget.set_focusable(true);
            widget.set_cursor_from_name(Some("ns-resize"));

            let motion = gtk::EventControllerMotion::new();
            let weak = widget.downgrade();
            motion.connect_motion(move |_, x, _| {
                let Some(widget) = weak.upgrade() else { return };
                let imp = widget.imp();
                let hover = imp.metrics().0.digit_at(x);
                if imp.hover.replace(hover) != hover {
                    widget.queue_draw();
                }
            });
            let weak = widget.downgrade();
            motion.connect_leave(move |_| {
                let Some(widget) = weak.upgrade() else { return };
                if widget.imp().hover.take().is_some() {
                    widget.queue_draw();
                }
            });
            widget.add_controller(motion);

            // Wheel up raises the digit under the pointer.
            let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
            let weak = widget.downgrade();
            scroll.connect_scroll(move |_, _, dy| {
                let Some(widget) = weak.upgrade() else {
                    return glib::Propagation::Proceed;
                };
                let imp = widget.imp();
                let Some(index) = imp.hover.get() else {
                    return glib::Propagation::Proceed;
                };
                let pending = imp.scroll.get() + dy;
                let notches = pending.trunc();
                imp.scroll.set(pending - notches);
                if notches != 0.0 {
                    imp.change_digit(index, -notches as i64);
                }
                glib::Propagation::Stop
            });
            widget.add_controller(scroll);

            // Left click: upper half of a digit raises it, lower half lowers
            // it. Right click: clear everything below the digit.
            let click = gtk::GestureClick::new();
            click.set_button(0);
            let weak = widget.downgrade();
            click.connect_pressed(move |gesture, _, x, y| {
                let Some(widget) = weak.upgrade() else { return };
                widget.grab_focus();
                let imp = widget.imp();
                let (layout, height, _) = imp.metrics();
                let Some(index) = layout.digit_at(x) else {
                    return;
                };
                if gesture.current_button() == gdk::BUTTON_SECONDARY {
                    imp.request(zero_below(imp.hz.get(), DigitLayout::place_value(index)));
                } else {
                    imp.change_digit(index, if y < height / 2.0 { 1 } else { -1 });
                }
            });
            widget.add_controller(click);

            // Typing a number enters a frequency in MHz.
            let keys = gtk::EventControllerKey::new();
            let weak = widget.downgrade();
            keys.connect_key_pressed(move |_, key, _, _| {
                let Some(widget) = weak.upgrade() else {
                    return glib::Propagation::Proceed;
                };
                let imp = widget.imp();
                let mut entry = imp.entry.borrow_mut();
                match key {
                    gdk::Key::Return | gdk::Key::KP_Enter => {
                        let Some(text) = entry.take() else {
                            return glib::Propagation::Proceed;
                        };
                        drop(entry);
                        if let Some(hz) = parse_mhz(&text) {
                            imp.request(hz);
                        }
                    }
                    gdk::Key::Escape => {
                        if entry.take().is_none() {
                            return glib::Propagation::Proceed;
                        }
                    }
                    gdk::Key::BackSpace => match entry.as_mut() {
                        Some(text) => {
                            text.pop();
                        }
                        None => return glib::Propagation::Proceed,
                    },
                    _ => match key.to_unicode() {
                        Some(ch) if ch.is_ascii_digit() || ch == '.' || ch == ',' => {
                            let text = entry.get_or_insert_with(String::new);
                            if text.len() < 14 {
                                text.push(ch);
                            }
                        }
                        _ => return glib::Propagation::Proceed,
                    },
                }
                widget.queue_draw();
                glib::Propagation::Stop
            });
            widget.add_controller(keys);

            // Leaving the widget abandons a half-typed number.
            let focus = gtk::EventControllerFocus::new();
            let weak = widget.downgrade();
            focus.connect_enter(move |_| {
                if let Some(widget) = weak.upgrade() {
                    widget.queue_draw();
                }
            });
            let weak = widget.downgrade();
            focus.connect_leave(move |_| {
                if let Some(widget) = weak.upgrade() {
                    widget.imp().entry.take();
                    widget.queue_draw();
                }
            });
            widget.add_controller(focus);
        }
    }

    impl WidgetImpl for FrequencyDisplay {
        fn measure(&self, orientation: gtk::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            let (layout, height, _) = self.metrics();
            let size = match orientation {
                gtk::Orientation::Horizontal => layout.width().ceil() as i32,
                _ => height.ceil() as i32 + 3,
            };
            (size, size, -1, -1)
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let (layout, height, baseline) = self.metrics();
            let warning = self.warning.get();
            let ink = |alpha: f32| {
                if warning {
                    gdk::RGBA::new(1.0, 0.72, 0.2, alpha)
                } else {
                    gdk::RGBA::new(1.0, 1.0, 1.0, alpha)
                }
            };

            // A number being typed replaces the digits until it is entered.
            if let Some(entry) = self.entry.borrow().as_ref() {
                self.text(
                    snapshot,
                    0.0,
                    &format!("{entry}▏ MHz"),
                    &gdk::RGBA::new(1.0, 0.9, 0.5, 1.0),
                );
                return;
            }

            if let Some(index) = self.hover.get() {
                let cell = graphene::Rect::new(
                    layout.x_of(index) as f32,
                    0.0,
                    layout.digit_width as f32,
                    height as f32,
                );
                snapshot.append_color(&gdk::RGBA::new(1.0, 1.0, 1.0, 0.14), &cell);
            }

            let hz = self.hz.get();
            let text = format!("{hz:0width$}", width = DIGITS);
            let leading_zeros = text
                .bytes()
                .take_while(|&byte| byte == b'0')
                .count()
                .min(DIGITS - 1);
            for (index, digit) in text.chars().enumerate() {
                // Leading zeros and placeholders recede; the hovered digit
                // always shows clearly.
                let alpha = if self.hover.get() == Some(index) {
                    1.0
                } else if index < leading_zeros {
                    0.22
                } else if self.dimmed.get() {
                    0.45
                } else {
                    0.95
                };
                self.text(
                    snapshot,
                    layout.x_of(index) + 1.0,
                    &digit.to_string(),
                    &ink(alpha),
                );
                // A dot after each group of three, drawn in the middle of
                // the gap rather than with the typeface's full stop, which
                // in a fixed-width face is as wide as a digit.
                if index % 3 == 0 && index + 1 < DIGITS {
                    let size = (layout.digit_width * 0.16).round().max(2.0);
                    let gap_middle =
                        layout.x_of(index) + layout.digit_width + layout.separator_width / 2.0;
                    let dot = graphene::Rect::new(
                        (gap_middle - size / 2.0).round() as f32,
                        (baseline - size).round() as f32,
                        size as f32,
                        size as f32,
                    );
                    let alpha = if index < leading_zeros { 0.22 } else { 0.6 };
                    snapshot.append_color(&ink(alpha), &dot);
                }
            }

            if self.obj().has_focus() {
                let line =
                    graphene::Rect::new(0.0, height as f32 + 1.0, layout.width() as f32, 2.0);
                snapshot.append_color(&gdk::RGBA::new(0.35, 0.6, 1.0, 0.9), &line);
            }
        }
    }
}

glib::wrapper! {
    pub struct FrequencyDisplay(ObjectSubclass<imp::FrequencyDisplay>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl FrequencyDisplay {
    /// `scale` is the size of the digits relative to the interface font.
    pub fn new(scale: f64) -> FrequencyDisplay {
        let display: FrequencyDisplay = glib::Object::new();
        display.imp().scale.set(scale);
        display
    }

    /// Called with the frequency in Hz the user asks for. The display does
    /// not change by itself: the owner calls `show` with what was tuned.
    pub fn on_change(&self, callback: impl Fn(f64) + 'static) {
        *self.imp().on_change.borrow_mut() = Some(Box::new(callback));
    }

    /// Shows a frequency. `dimmed` marks it as a placeholder; `warning`
    /// marks it as out of reach of the receiver.
    pub fn show(&self, hz: f64, dimmed: bool, warning: bool) {
        let imp = self.imp();
        let hz = hz.round().clamp(0.0, MAX_HZ as f64) as u64;
        let changed = imp.hz.replace(hz) != hz;
        let changed = (imp.dimmed.replace(dimmed) != dimmed) | changed;
        let changed = (imp.warning.replace(warning) != warning) | changed;
        if changed {
            self.queue_draw();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LAYOUT: DigitLayout = DigitLayout {
        digit_width: 20.0,
        separator_width: 8.0,
    };

    #[test]
    fn digits_are_grouped_in_threes_from_the_right() {
        // G . MMM . kkk . hhh
        assert_eq!(LAYOUT.x_of(0), 0.0);
        assert_eq!(LAYOUT.x_of(1), 28.0);
        assert_eq!(LAYOUT.x_of(3), 68.0);
        assert_eq!(LAYOUT.x_of(4), 96.0);
        assert_eq!(LAYOUT.x_of(7), 164.0);
        assert_eq!(LAYOUT.width(), 224.0);
    }

    #[test]
    fn pointer_positions_map_to_digits() {
        assert_eq!(LAYOUT.digit_at(5.0), Some(0));
        assert_eq!(LAYOUT.digit_at(23.0), None, "the separator is not a digit");
        assert_eq!(LAYOUT.digit_at(30.0), Some(1));
        assert_eq!(LAYOUT.digit_at(223.0), Some(9));
        assert_eq!(LAYOUT.digit_at(224.0), None);
        assert_eq!(LAYOUT.digit_at(-1.0), None);
    }

    #[test]
    fn place_values() {
        assert_eq!(DigitLayout::place_value(0), 1_000_000_000);
        assert_eq!(DigitLayout::place_value(3), 1_000_000);
        assert_eq!(DigitLayout::place_value(9), 1);
    }

    #[test]
    fn steps_carry_and_stop_at_the_ends() {
        assert_eq!(step(14_193_090, 1, 1000), 14_194_090);
        assert_eq!(step(14_199_990, 1, 10), 14_200_000);
        assert_eq!(step(14_000_000, -1, 1), 13_999_999);
        assert_eq!(step(500, -1, 1000), 0);
        assert_eq!(step(9_999_999_990, 3, 10), 9_999_999_999);
    }

    #[test]
    fn right_click_clears_the_lower_digits() {
        assert_eq!(zero_below(14_193_090, 1000), 14_193_000);
        assert_eq!(zero_below(14_193_090, 1_000_000), 14_000_000);
        assert_eq!(zero_below(14_193_090, 1), 14_193_090);
    }

    #[test]
    fn typed_frequencies_are_megahertz() {
        assert_eq!(parse_mhz("14.2"), Some(14_200_000));
        assert_eq!(parse_mhz(" 7,0305 "), Some(7_030_500));
        assert_eq!(parse_mhz("0.198"), Some(198_000));
        assert_eq!(parse_mhz("145"), Some(145_000_000));
        assert_eq!(parse_mhz(""), None);
        assert_eq!(parse_mhz("1.2.3"), None);
        assert_eq!(parse_mhz("99999"), None);
    }
}
