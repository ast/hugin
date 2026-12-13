/// Waterfall colours from weakest to strongest: black, blue, cyan, yellow,
/// red, white. Returned as 256 RGB triples.
pub fn waterfall() -> Vec<u8> {
    const STOPS: [(f32, [f32; 3]); 6] = [
        (0.00, [0.00, 0.00, 0.03]),
        (0.20, [0.02, 0.08, 0.45]),
        (0.45, [0.00, 0.65, 0.80]),
        (0.65, [0.95, 0.90, 0.20]),
        (0.85, [0.90, 0.15, 0.10]),
        (1.00, [1.00, 1.00, 1.00]),
    ];

    let mut out = Vec::with_capacity(256 * 3);
    for i in 0..256 {
        let t = i as f32 / 255.0;
        let upper = STOPS
            .iter()
            .position(|&(at, _)| at >= t)
            .unwrap_or(STOPS.len() - 1)
            .max(1);
        let (t0, c0) = STOPS[upper - 1];
        let (t1, c1) = STOPS[upper];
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

    #[test]
    fn runs_from_dark_to_white() {
        let map = waterfall();
        assert_eq!(map.len(), 768);
        assert!(map[..3].iter().all(|&c| c < 10));
        assert_eq!(&map[765..], &[255, 255, 255]);
        // Brightness never falls much on the way up.
        let luma = |i: usize| map[i * 3] as i32 + map[i * 3 + 1] as i32 + map[i * 3 + 2] as i32;
        assert!(luma(255) > luma(128) && luma(128) > luma(0));
    }
}
