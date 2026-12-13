//! Turns a passband edge dragged on the display into the demodulator
//! setting that moves it, going by the roles the demodulator gives its
//! settings. No demodulator is known here by name.

use crate::spectrum_view::Edge;
use hugin_proto::ChannelState;
use hugin_types::{ParamKind, ParamRole, ParamValue};

/// The setting of `channel` to change, and its new value, to bring `edge`
/// of the passband to `freq_hz`, as near as the setting's steps and limits
/// allow. `None` if the demodulator has no such setting or it would not
/// change.
pub fn edge_change(
    channel: &ChannelState,
    edge: Edge,
    freq_hz: f64,
) -> Option<(String, ParamValue)> {
    let offset = freq_hz - channel.freq_hz;
    let (low, high) = (channel.passband.0 as f64, channel.passband.1 as f64);
    let with_role = |role: ParamRole| {
        channel
            .params
            .iter()
            .find(|(desc, _)| desc.role == Some(role))
    };

    let (param, wanted) = match with_role(ParamRole::PassbandWidth) {
        // A passband centred on the channel: both edges move together.
        Some(width) => (width, 2.0 * offset.abs()),
        None => {
            // A passband to one side: the farther edge tells which side.
            let outer_is_high = high.abs() >= low.abs();
            let side = if outer_is_high { 1.0 } else { -1.0 };
            let role = if (edge == Edge::High) == outer_is_high {
                ParamRole::PassbandOuter
            } else {
                ParamRole::PassbandInner
            };
            (with_role(role)?, (offset * side).max(0.0))
        }
    };
    let (desc, current) = param;
    let ParamKind::Float { min, max, step, .. } = desc.kind else {
        return None;
    };
    let snapped = if step > 0.0 {
        (wanted / step).round() * step
    } else {
        wanted
    };
    let value = snapped.clamp(min, max);
    if current.as_float() == Some(value) {
        return None;
    }
    Some((desc.id.clone(), ParamValue::Float(value)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use hugin_proto::ChannelStatus;
    use hugin_types::{ChannelId, ParamDesc, ParamFlags};

    fn param(id: &str, role: ParamRole, range: (f64, f64), value: f64) -> (ParamDesc, ParamValue) {
        let desc = ParamDesc {
            id: id.into(),
            label: id.into(),
            group: None,
            kind: ParamKind::Float {
                min: range.0,
                max: range.1,
                step: 50.0,
                log: false,
            },
            default: ParamValue::Float(value),
            unit: None,
            flags: ParamFlags::default(),
            role: Some(role),
        };
        (desc, ParamValue::Float(value))
    }

    fn channel(passband: (f32, f32), params: Vec<(ParamDesc, ParamValue)>) -> ChannelState {
        ChannelState {
            id: ChannelId(1),
            freq_hz: 7_100_000.0,
            demod: "test".into(),
            passband,
            status: ChannelStatus::Active,
            params,
        }
    }

    fn sideband(passband: (f32, f32)) -> ChannelState {
        channel(
            passband,
            vec![
                param("low_cut", ParamRole::PassbandInner, (0.0, 1000.0), 150.0),
                param(
                    "high_cut",
                    ParamRole::PassbandOuter,
                    (1500.0, 4500.0),
                    2800.0,
                ),
            ],
        )
    }

    fn float(id: &str, value: f64) -> Option<(String, ParamValue)> {
        Some((id.to_string(), ParamValue::Float(value)))
    }

    #[test]
    fn upper_sideband_edges() {
        let usb = sideband((150.0, 2800.0));
        // Snapped to the setting's step.
        assert_eq!(
            edge_change(&usb, Edge::High, 7_102_410.0),
            float("high_cut", 2400.0)
        );
        assert_eq!(
            edge_change(&usb, Edge::Low, 7_100_320.0),
            float("low_cut", 300.0)
        );
        // Held at the setting's limits.
        assert_eq!(
            edge_change(&usb, Edge::High, 7_100_100.0),
            float("high_cut", 1500.0)
        );
        // The low cut cannot cross the carrier.
        assert_eq!(
            edge_change(&usb, Edge::Low, 7_099_000.0),
            float("low_cut", 0.0)
        );
        // Nothing to do where it already is.
        assert_eq!(edge_change(&usb, Edge::High, 7_102_810.0), None);
    }

    #[test]
    fn lower_sideband_is_mirrored() {
        let lsb = sideband((-2800.0, -150.0));
        // The lower edge is the far one here.
        assert_eq!(
            edge_change(&lsb, Edge::Low, 7_097_600.0),
            float("high_cut", 2400.0)
        );
        assert_eq!(
            edge_change(&lsb, Edge::High, 7_099_700.0),
            float("low_cut", 300.0)
        );
    }

    #[test]
    fn a_centred_passband_keeps_its_symmetry() {
        let am = channel(
            (-4000.0, 4000.0),
            vec![param(
                "bandwidth",
                ParamRole::PassbandWidth,
                (2000.0, 12_000.0),
                8000.0,
            )],
        );
        assert_eq!(
            edge_change(&am, Edge::High, 7_103_000.0),
            float("bandwidth", 6000.0)
        );
        assert_eq!(
            edge_change(&am, Edge::Low, 7_097_500.0),
            float("bandwidth", 5000.0)
        );
    }

    #[test]
    fn without_roles_nothing_is_changed() {
        let plain = channel((-100.0, 100.0), Vec::new());
        assert_eq!(edge_change(&plain, Edge::High, 7_100_500.0), None);
    }
}
