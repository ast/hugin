use serde::{Deserialize, Serialize};

/// The colours the waterfall runs through from the weakest level to the
/// strongest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Palette {
    /// Black, blue, cyan, yellow, red, white: the most colours, so the
    /// most levels told apart at a glance.
    #[default]
    Classic,
    /// From dark violet over red and orange to pale yellow, evenly
    /// brighter all the way: twice as strong looks twice as bright, and
    /// it reads the same without colour vision.
    Even,
    /// Black to white.
    Grey,
    /// Black over amber to white: easy on eyes used to the dark.
    Amber,
}

/// A colour at a share of the way from weakest to strongest.
pub type Stop = (f32, [f32; 3]);

impl Palette {
    pub const ALL: [Palette; 4] = [
        Palette::Classic,
        Palette::Even,
        Palette::Grey,
        Palette::Amber,
    ];

    /// As it is written in settings, actions and scripts.
    pub fn name(self) -> &'static str {
        match self {
            Palette::Classic => "classic",
            Palette::Even => "even",
            Palette::Grey => "grey",
            Palette::Amber => "amber",
        }
    }

    /// As it is shown.
    pub fn label(self) -> &'static str {
        match self {
            Palette::Classic => "Classic",
            Palette::Even => "Even",
            Palette::Grey => "Grey",
            Palette::Amber => "Amber",
        }
    }

    /// The palette called `name`, however it is capitalised.
    pub fn parse(name: &str) -> Option<Palette> {
        let name = name.to_lowercase();
        Palette::ALL
            .into_iter()
            .find(|palette| palette.name() == name || (name == "gray" && *palette == Palette::Grey))
    }

    /// The colours it runs through, weakest first; between them it is
    /// mixed.
    pub fn stops(self) -> &'static [Stop] {
        match self {
            Palette::Classic => &[
                (0.00, [0.00, 0.00, 0.03]),
                (0.20, [0.02, 0.08, 0.45]),
                (0.45, [0.00, 0.65, 0.80]),
                (0.65, [0.95, 0.90, 0.20]),
                (0.85, [0.90, 0.15, 0.10]),
                (1.00, [1.00, 1.00, 1.00]),
            ],
            Palette::Even => &[
                (0.00, [0.00, 0.00, 0.02]),
                (0.25, [0.30, 0.17, 0.48]),
                (0.50, [0.74, 0.35, 0.42]),
                (0.75, [0.98, 0.64, 0.25]),
                (1.00, [1.00, 0.98, 0.72]),
            ],
            Palette::Grey => &[(0.00, [0.00, 0.00, 0.00]), (1.00, [1.00, 1.00, 1.00])],
            Palette::Amber => &[
                (0.00, [0.02, 0.01, 0.00]),
                (0.50, [0.55, 0.28, 0.02]),
                (0.85, [1.00, 0.72, 0.20]),
                (1.00, [1.00, 0.97, 0.85]),
            ],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palettes_are_known_by_name() {
        for palette in Palette::ALL {
            assert_eq!(Palette::parse(palette.name()), Some(palette));
            assert_eq!(Palette::parse(palette.label()), Some(palette));
        }
        assert_eq!(Palette::parse("gray"), Some(Palette::Grey));
        assert_eq!(Palette::parse("rainbow"), None);
    }

    #[test]
    fn stops_run_from_the_weakest_to_the_strongest() {
        for palette in Palette::ALL {
            let stops = palette.stops();
            assert_eq!(stops.first().unwrap().0, 0.0);
            assert_eq!(stops.last().unwrap().0, 1.0);
            assert!(stops.windows(2).all(|pair| pair[0].0 < pair[1].0));
        }
    }
}
