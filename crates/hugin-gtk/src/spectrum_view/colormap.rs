use crate::palette::Palette;

/// The waterfall's colours from weakest to strongest in a palette, as
/// 256 RGB triples.
pub fn waterfall(palette: Palette) -> Vec<u8> {
    let stops = palette.stops();
    let mut out = Vec::with_capacity(256 * 3);
    for i in 0..256 {
        let t = i as f32 / 255.0;
        let upper = stops
            .iter()
            .position(|&(at, _)| at >= t)
            .unwrap_or(stops.len() - 1)
            .max(1);
        let (t0, c0) = stops[upper - 1];
        let (t1, c1) = stops[upper];
        let mix = ((t - t0) / (t1 - t0)).clamp(0.0, 1.0);
        for channel in 0..3 {
            let value = c0[channel] + (c1[channel] - c0[channel]) * mix;
            out.push((value * 255.0).round() as u8);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How bright a colour looks, from 0 to 1.
    fn luma(color: &[u8]) -> f32 {
        (0.2126 * color[0] as f32 + 0.7152 * color[1] as f32 + 0.0722 * color[2] as f32) / 255.0
    }

    #[test]
    fn runs_from_dark_to_bright() {
        for palette in Palette::ALL {
            let map = waterfall(palette);
            assert_eq!(map.len(), 768);
            assert!(luma(&map[..3]) < 0.02, "{palette:?}");
            assert!(luma(&map[765..]) > 0.9, "{palette:?}");
            assert!(luma(&map[384..387]) > luma(&map[..3]), "{palette:?}");
        }
    }

    #[test]
    fn all_but_the_classic_grow_brighter_all_the_way() {
        for palette in [Palette::Even, Palette::Grey, Palette::Amber] {
            let map = waterfall(palette);
            let lumas: Vec<f32> = map.chunks(3).map(luma).collect();
            assert!(
                lumas.windows(2).all(|pair| pair[1] >= pair[0] - 1e-3),
                "{palette:?}"
            );
        }
    }

    #[test]
    fn the_even_one_is_even() {
        // Its brightness rises by about as much over every quarter.
        let map = waterfall(Palette::Even);
        let at = |index: usize| luma(&map[index * 3..index * 3 + 3]);
        let steps = [
            at(64) - at(0),
            at(128) - at(64),
            at(192) - at(128),
            at(255) - at(192),
        ];
        for step in steps {
            assert!((0.15..0.35).contains(&step), "{steps:?}");
        }
    }
}
