//! Which part of the display the pointer is on.

use super::edge::Edge;

/// Width of the strip at the left of the plot, holding the level labels,
/// where dragging and scrolling change the level scale.
pub(super) const LEVEL_STRIP: f64 = 72.0;

/// How near the pointer must be to the line between plot and waterfall to
/// take hold of it, in pixels.
const SPLIT_GRIP: f64 = 5.0;

/// How near the pointer must be to an edge of the passband to take hold of
/// it, in pixels.
const EDGE_GRIP: f64 = 4.0;

/// The part of the display under the pointer, by what dragging there does.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Zone {
    /// The line between plot and waterfall: moves it.
    Split,
    /// An edge of the selected channel's passband: moves it.
    Edge(Edge),
    /// The level labels: moves the level scale.
    Levels,
    /// The name of a known frequency: a click tunes to it.
    Label(usize),
    /// Anywhere else: pans in frequency, and a click tunes.
    Band,
}

/// The zone at a pointer position, given the height of the plot and where
/// the edges of the selected channel's passband are drawn, if it has one.
pub(super) fn zone_at(x: f64, y: f64, plot_height: f64, edges: Option<(f64, f64)>) -> Zone {
    // The nearer edge, if within reach; the passband is only drawn on the
    // plot.
    let edge = edges.filter(|_| y < plot_height).and_then(|(low, high)| {
        let (edge, distance) = if (x - low).abs() <= (x - high).abs() {
            (Edge::Low, (x - low).abs())
        } else {
            (Edge::High, (x - high).abs())
        };
        (distance <= EDGE_GRIP).then_some(edge)
    });
    if (y - plot_height).abs() <= SPLIT_GRIP {
        Zone::Split
    } else if let Some(edge) = edge {
        Zone::Edge(edge)
    } else if x < LEVEL_STRIP && y < plot_height {
        Zone::Levels
    } else {
        Zone::Band
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zones() {
        // A plot 200 pixels high.
        assert_eq!(zone_at(10.0, 100.0, 200.0, None), Zone::Levels);
        assert_eq!(zone_at(300.0, 100.0, 200.0, None), Zone::Band);
        assert_eq!(zone_at(300.0, 203.0, 200.0, None), Zone::Split);
        assert_eq!(zone_at(10.0, 197.0, 200.0, None), Zone::Split);
        // The waterfall has no level scale.
        assert_eq!(zone_at(10.0, 400.0, 200.0, None), Zone::Band);
    }

    #[test]
    fn passband_edges_can_be_taken_hold_of() {
        let edges = Some((400.0, 430.0));
        assert_eq!(zone_at(398.0, 100.0, 200.0, edges), Zone::Edge(Edge::Low));
        assert_eq!(zone_at(433.0, 100.0, 200.0, edges), Zone::Edge(Edge::High));
        // Between them, and beside them, a click still tunes.
        assert_eq!(zone_at(415.0, 100.0, 200.0, edges), Zone::Band);
        assert_eq!(zone_at(440.0, 100.0, 200.0, edges), Zone::Band);
        // Not on the waterfall, where the passband is not drawn.
        assert_eq!(zone_at(400.0, 300.0, 200.0, edges), Zone::Band);
        // A passband only a few pixels wide: the nearer edge.
        let narrow = Some((400.0, 403.0));
        assert_eq!(zone_at(401.0, 100.0, 200.0, narrow), Zone::Edge(Edge::Low));
        assert_eq!(zone_at(402.0, 100.0, 200.0, narrow), Zone::Edge(Edge::High));
    }
}
