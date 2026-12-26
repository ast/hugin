use super::edge::Edge;
use super::view::View;
use crate::display_settings::DisplaySettings;
use hugin_bandplan::Station;

/// What the press in progress began as.
#[derive(Debug, Clone)]
pub(super) enum Press {
    Split {
        y: f64,
    },
    Levels {
        display: DisplaySettings,
    },
    Edge {
        edge: Edge,
        x: f64,
    },
    /// Where a drag pans and a click tunes.
    Pan {
        view: View,
        /// Whether it has become a drag.
        moved: bool,
        click: Click,
    },
}

/// What a press that never became a drag tunes to.
#[derive(Debug, Clone)]
pub(super) enum Click {
    /// The place, at this x.
    Place(f64),
    /// What the name pressed on stands for. The station itself, as the
    /// names are laid out anew while the button is down.
    Station(Station),
}
