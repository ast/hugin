use super::param::Param;
use gtk::glib;

/// Something the program can be told to do: from a menu, a key, a control
/// or a script. One list, so that whatever can be done one way can be done
/// every way.
#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    /// Tune the channel to a frequency in Hz.
    Tune(f64),
    /// Tune the channel up or down by so many Hz, landing on multiples.
    TuneStep(i32),
    /// Tune the channel to the frequency under the pointer.
    TuneHere,
    /// Centre the receiver on a frequency in Hz.
    Center(f64),
    CenterHere,
    /// Centre the receiver on the channel.
    CenterOnChannel,
    /// Use a demodulator, by id or short name.
    Mode(String),
    ModeNext,
    ModePrevious,
    /// Use a filter preset of the mode, by its label.
    Preset(String),
    PresetWider,
    PresetNarrower,
    /// Set a setting of the demodulator: its id, and the value as typed.
    ChannelParam(String, String),
    /// Step a setting of the demodulator by so many of its own steps.
    ChannelParamStep(String, i32),
    DeviceParam(String, String),
    DeviceParamStep(String, i32),
    /// Multiply the width of the view; below one zooms in.
    Zoom(f64),
    ZoomIn,
    ZoomOut,
    /// Show the receiver's whole band.
    ViewAll,
    /// Bring the channel to the middle of the view.
    ViewChannel,
    /// Move the view by a share of its width; positive goes up in frequency.
    Pan(f64),
    FitLevels,
    ResetDisplay,
    /// Move the top of the spectrum plot by so many dB.
    RefStep(i32),
    /// Change the height of the spectrum plot by so many dB.
    RangeStep(i32),
    /// Trace decay in dB per second; zero for none.
    Decay(f64),
    /// The colours of the waterfall: classic, even, grey or amber.
    Palette(String),
    /// Leave the engine and connect to another: `local`, an address
    /// (quic:HOST:PORT, unix:PATH) or the name one announces itself under.
    Engine(String),
    /// Trust the engine that was met for the first time and is being
    /// asked about, and connect to it. The text is the fingerprint of
    /// the key it showed: an answer about another key changes nothing.
    EngineTrust(String),
    /// Keep the strongest level each frequency has had as a second curve.
    PeakHold(bool),
    /// Forget the strongest levels kept.
    PeakClear,
    /// Show or hide the settings panel.
    Panel(bool),
    /// Start or stop the receiver.
    Stream(bool),
    SampleRate(f64),
    FftSize(i32),
    RowsPerSecond(f64),
    /// The FFT window: hann, hamming or blackman-harris.
    Window(String),
    /// Volume from 0 to 1.
    Volume(f64),
    /// Change the volume by so many hundredths.
    VolumeStep(i32),
    Mute(bool),
    /// Show or hide the strip of bands on the display.
    Bands(bool),
    /// Show or hide the names of known frequencies on the display.
    Labels(bool),
    /// Go to the band a frequency in Hz is in: tune to its middle and
    /// show the whole of it.
    BandAt(f64),
    /// Tune to the beginning of the band so many bands up or down.
    BandStep(i32),
    /// Tune to the known frequency so many up or down, in its mode.
    StationStep(i32),
    /// Bookmark the channel's frequency and mode under a name; without a
    /// name, under its frequency.
    BookmarkAdd(String),
    /// Remove the bookmark at the channel's frequency.
    BookmarkRemove,
    /// Read the band plan files again.
    PlanReload,
    /// Fetch the season's broadcast schedules and the space weather now.
    DataUpdate,
    /// Bring up the display's menu, at the pointer or in the middle.
    Menu,
    /// Give the display the keyboard.
    FocusDisplay,
    /// Show which keys do what.
    Shortcuts,
    /// Show what the program is.
    About,
    Quit,
}

/// What kind of state an action has, which menus show and scripts can read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// None: the action just does something.
    None,
    /// On or off; activating it switches.
    Switch,
    /// One of several, of the type of the parameter; activating it with a
    /// value chooses that.
    Choice,
}

/// An action as the user meets it: its name, what it takes, what it is for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ActionSpec {
    pub name: &'static str,
    pub param: Param,
    pub state: State,
    pub about: &'static str,
}

const fn spec(name: &'static str, param: Param, state: State, about: &'static str) -> ActionSpec {
    ActionSpec {
        name,
        param,
        state,
        about,
    }
}

/// Every action there is.
pub const ACTIONS: &[ActionSpec] = &[
    spec(
        "tune",
        Param::Float,
        State::None,
        "Tune the channel to a frequency in Hz",
    ),
    spec(
        "tune-step",
        Param::Int,
        State::None,
        "Tune up or down by so many Hz, onto multiples of it",
    ),
    spec(
        "tune-here",
        Param::None,
        State::None,
        "Tune to the frequency under the pointer",
    ),
    spec(
        "center",
        Param::Float,
        State::None,
        "Centre the receiver on a frequency in Hz",
    ),
    spec(
        "center-here",
        Param::None,
        State::None,
        "Centre the receiver under the pointer",
    ),
    spec(
        "center-on-channel",
        Param::None,
        State::None,
        "Centre the receiver on the channel",
    ),
    spec(
        "mode",
        Param::Text,
        State::Choice,
        "Demodulator, by id or short name: am, usb, lsb, cw",
    ),
    spec(
        "mode-next",
        Param::None,
        State::None,
        "The next demodulator",
    ),
    spec(
        "mode-previous",
        Param::None,
        State::None,
        "The previous demodulator",
    ),
    spec(
        "preset",
        Param::Text,
        State::Choice,
        "Filter preset of the mode, by its label, like '2.4 k'",
    ),
    spec(
        "preset-wider",
        Param::None,
        State::None,
        "The next wider filter preset",
    ),
    spec(
        "preset-narrower",
        Param::None,
        State::None,
        "The next narrower filter preset",
    ),
    spec(
        "channel-param",
        Param::TextText,
        State::None,
        "Set a setting of the demodulator: id and value",
    ),
    spec(
        "channel-param-step",
        Param::TextInt,
        State::None,
        "Step a setting of the demodulator: id and steps",
    ),
    spec(
        "device-param",
        Param::TextText,
        State::None,
        "Set a setting of the receiver: id and value",
    ),
    spec(
        "device-param-step",
        Param::TextInt,
        State::None,
        "Step a setting of the receiver: id and steps",
    ),
    spec(
        "zoom",
        Param::Float,
        State::None,
        "Multiply the width of the view; below 1 zooms in",
    ),
    spec(
        "zoom-in",
        Param::None,
        State::None,
        "Zoom in, about the pointer",
    ),
    spec(
        "zoom-out",
        Param::None,
        State::None,
        "Zoom out, about the pointer",
    ),
    spec(
        "view-all",
        Param::None,
        State::None,
        "Show the receiver's whole band",
    ),
    spec(
        "view-channel",
        Param::None,
        State::None,
        "Bring the channel to the middle of the view",
    ),
    spec(
        "pan",
        Param::Float,
        State::None,
        "Move the view by a share of its width; positive goes up",
    ),
    spec(
        "fit-levels",
        Param::None,
        State::None,
        "Fit the level scales to the signal, once",
    ),
    spec(
        "reset-display",
        Param::None,
        State::None,
        "The layout the program starts with, levels fitted",
    ),
    spec(
        "ref-step",
        Param::Int,
        State::None,
        "Move the top of the spectrum plot by so many dB",
    ),
    spec(
        "range-step",
        Param::Int,
        State::None,
        "Change the height of the spectrum plot by so many dB",
    ),
    spec(
        "decay",
        Param::Float,
        State::Choice,
        "Trace decay in dB per second; 0 for none",
    ),
    spec(
        "engine",
        Param::Text,
        State::Choice,
        "Connect to another engine: local, quic:HOST:PORT, unix:PATH or an announced name",
    ),
    spec(
        "engine-trust",
        Param::Text,
        State::None,
        "Trust the engine being asked about, if this is the fingerprint of its key (SHA256:…)",
    ),
    spec(
        "palette",
        Param::Text,
        State::Choice,
        "Colours of the waterfall: classic, even, grey or amber",
    ),
    spec(
        "peak-hold",
        Param::None,
        State::Switch,
        "Keep the strongest level each frequency has had as a second curve",
    ),
    spec(
        "peak-clear",
        Param::None,
        State::None,
        "Forget the strongest levels kept, and keep them anew",
    ),
    spec(
        "panel",
        Param::None,
        State::Switch,
        "Show the settings panel",
    ),
    spec(
        "stream",
        Param::None,
        State::Switch,
        "The receiver is streaming",
    ),
    spec(
        "sample-rate",
        Param::Float,
        State::None,
        "Sample rate of the receiver in Hz",
    ),
    spec(
        "fft-size",
        Param::Int,
        State::None,
        "FFT length of the spectrum, a power of two",
    ),
    spec(
        "rows-per-second",
        Param::Float,
        State::None,
        "Spectrum rows per second",
    ),
    spec(
        "window",
        Param::Text,
        State::Choice,
        "FFT window: hann, hamming or blackman-harris",
    ),
    spec("volume", Param::Float, State::None, "Volume, from 0 to 1"),
    spec(
        "volume-step",
        Param::Int,
        State::None,
        "Change the volume by so many hundredths",
    ),
    spec("mute", Param::None, State::Switch, "No sound"),
    spec(
        "bands",
        Param::None,
        State::Switch,
        "Show the strip of bands on the display",
    ),
    spec(
        "labels",
        Param::None,
        State::Switch,
        "Show the names of known frequencies on the display",
    ),
    spec(
        "band-at",
        Param::Float,
        State::None,
        "Go to the band a frequency in Hz is in: tune to its middle and show all of it",
    ),
    spec(
        "band-step",
        Param::Int,
        State::None,
        "Tune to the beginning of the band so many bands up or down",
    ),
    spec(
        "station-step",
        Param::Int,
        State::None,
        "Tune to the known frequency so many up or down, in its mode",
    ),
    spec(
        "bookmark-add",
        Param::Text,
        State::None,
        "Bookmark the channel under a name; '' names it by its frequency",
    ),
    spec(
        "bookmark-remove",
        Param::None,
        State::None,
        "Remove the bookmark at the channel's frequency",
    ),
    spec(
        "plan-reload",
        Param::None,
        State::None,
        "Read the band plan files again",
    ),
    spec(
        "data-update",
        Param::None,
        State::None,
        "Fetch the broadcast schedules (EiBi) and the space weather (NOAA) now",
    ),
    spec(
        "menu",
        Param::None,
        State::None,
        "Bring up the display's menu",
    ),
    spec(
        "focus-display",
        Param::None,
        State::None,
        "Give the display the keyboard",
    ),
    spec(
        "shortcuts",
        Param::None,
        State::None,
        "Show which keys do what",
    ),
    spec(
        "about",
        Param::None,
        State::None,
        "Show what the program is",
    ),
    spec("quit", Param::None, State::None, "End the program"),
];

/// The action called `name`.
pub fn find(name: &str) -> Option<&'static ActionSpec> {
    ACTIONS.iter().find(|spec| spec.name == name)
}

impl Act {
    /// What activating the action `name` with `value` asks for. For a
    /// switch, `value` is the position wanted. `None` if there is no such
    /// action or the value is of the wrong type.
    pub fn parse(name: &str, value: Option<&glib::Variant>) -> Option<Act> {
        let float = || value?.get::<f64>();
        let int = || value?.get::<i32>();
        let text = || value?.get::<String>();
        let on = || value?.get::<bool>();
        let pair = || value?.get::<(String, String)>();
        let stepped = || value?.get::<(String, i32)>();
        // What takes nothing must be given nothing.
        let plain = |act: Act| value.is_none().then_some(act);
        match name {
            "tune" => float().map(Act::Tune),
            "tune-step" => int().map(Act::TuneStep),
            "tune-here" => plain(Act::TuneHere),
            "center" => float().map(Act::Center),
            "center-here" => plain(Act::CenterHere),
            "center-on-channel" => plain(Act::CenterOnChannel),
            "mode" => text().map(Act::Mode),
            "mode-next" => plain(Act::ModeNext),
            "mode-previous" => plain(Act::ModePrevious),
            "preset" => text().map(Act::Preset),
            "preset-wider" => plain(Act::PresetWider),
            "preset-narrower" => plain(Act::PresetNarrower),
            "channel-param" => pair().map(|(id, value)| Act::ChannelParam(id, value)),
            "channel-param-step" => stepped().map(|(id, steps)| Act::ChannelParamStep(id, steps)),
            "device-param" => pair().map(|(id, value)| Act::DeviceParam(id, value)),
            "device-param-step" => stepped().map(|(id, steps)| Act::DeviceParamStep(id, steps)),
            "zoom" => float().map(Act::Zoom),
            "zoom-in" => plain(Act::ZoomIn),
            "zoom-out" => plain(Act::ZoomOut),
            "view-all" => plain(Act::ViewAll),
            "view-channel" => plain(Act::ViewChannel),
            "pan" => float().map(Act::Pan),
            "fit-levels" => plain(Act::FitLevels),
            "reset-display" => plain(Act::ResetDisplay),
            "ref-step" => int().map(Act::RefStep),
            "range-step" => int().map(Act::RangeStep),
            "decay" => float().map(Act::Decay),
            "palette" => text().map(Act::Palette),
            "engine" => text().map(Act::Engine),
            "engine-trust" => text().map(Act::EngineTrust),
            "peak-hold" => on().map(Act::PeakHold),
            "peak-clear" => plain(Act::PeakClear),
            "panel" => on().map(Act::Panel),
            "stream" => on().map(Act::Stream),
            "sample-rate" => float().map(Act::SampleRate),
            "fft-size" => int().map(Act::FftSize),
            "rows-per-second" => float().map(Act::RowsPerSecond),
            "window" => text().map(Act::Window),
            "volume" => float().map(Act::Volume),
            "volume-step" => int().map(Act::VolumeStep),
            "mute" => on().map(Act::Mute),
            "bands" => on().map(Act::Bands),
            "labels" => on().map(Act::Labels),
            "band-at" => float().map(Act::BandAt),
            "band-step" => int().map(Act::BandStep),
            "station-step" => int().map(Act::StationStep),
            "bookmark-add" => text().map(Act::BookmarkAdd),
            "bookmark-remove" => plain(Act::BookmarkRemove),
            "plan-reload" => plain(Act::PlanReload),
            "data-update" => plain(Act::DataUpdate),
            "menu" => plain(Act::Menu),
            "focus-display" => plain(Act::FocusDisplay),
            "shortcuts" => plain(Act::Shortcuts),
            "about" => plain(Act::About),
            "quit" => plain(Act::Quit),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gtk::glib::prelude::*;

    /// A value of the type an action takes.
    fn sample(spec: &ActionSpec) -> Option<glib::Variant> {
        if spec.state == State::Switch {
            return Some(true.to_variant());
        }
        match spec.param {
            Param::None => None,
            Param::Float => Some(1.5f64.to_variant()),
            Param::Int => Some(3i32.to_variant()),
            Param::Text => Some("x".to_variant()),
            Param::TextText => Some(("a", "b").to_variant()),
            Param::TextInt => Some(("a", 2i32).to_variant()),
        }
    }

    #[test]
    fn every_action_listed_can_be_carried_out() {
        for spec in ACTIONS {
            let value = sample(spec);
            assert!(
                Act::parse(spec.name, value.as_ref()).is_some(),
                "'{}' is listed but not understood",
                spec.name
            );
            assert!(!spec.about.is_empty());
            // Names are what GTK allows in a detailed action name.
            assert!(
                spec.name
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c == '-'),
                "{}",
                spec.name
            );
            // The example of its parameter really is of its type.
            if let Some(ty) = spec.param.variant_type() {
                let text = spec.param.example();
                let inner = &text[1..text.len() - 1];
                let parsed = glib::Variant::parse(Some(ty), inner);
                assert!(parsed.is_ok(), "{}: {text}", spec.name);
            }
        }
    }

    #[test]
    fn names_are_not_used_twice() {
        for (index, spec) in ACTIONS.iter().enumerate() {
            assert!(
                ACTIONS[..index].iter().all(|other| other.name != spec.name),
                "{}",
                spec.name
            );
        }
        assert_eq!(find("tune-step").map(|spec| spec.param), Some(Param::Int));
        assert_eq!(find("fly"), None);
    }

    #[test]
    fn wrong_values_are_refused() {
        assert_eq!(Act::parse("tune", Some(&7i32.to_variant())), None);
        assert_eq!(Act::parse("tune", None), None);
        assert_eq!(Act::parse("quit", Some(&1i32.to_variant())), None);
        assert_eq!(Act::parse("fly", None), None);
        assert_eq!(
            Act::parse(
                "channel-param-step",
                Some(&("high_cut", -2i32).to_variant())
            ),
            Some(Act::ChannelParamStep("high_cut".into(), -2))
        );
    }
}
