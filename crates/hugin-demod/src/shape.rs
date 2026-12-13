use hugin_plugin_api::PluginError;
use hugin_types::{ParamDesc, ParamFlags, ParamKind, ParamValue};

/// How steeply a channel filter falls at its edges. A sharper filter keeps
/// more of a neighbouring signal out, at the price of a longer delay and
/// more ringing on clicks and keying.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Shape {
    Sharp,
    #[default]
    Normal,
    Soft,
}

impl Shape {
    pub(crate) const ID: &'static str = "shape";

    const ALL: [Shape; 3] = [Shape::Sharp, Shape::Normal, Shape::Soft];

    fn value(self) -> &'static str {
        match self {
            Shape::Sharp => "sharp",
            Shape::Normal => "normal",
            Shape::Soft => "soft",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Shape::Sharp => "Sharp",
            Shape::Normal => "Normal",
            Shape::Soft => "Soft",
        }
    }

    /// The one of three values, given sharpest first, that belongs to this
    /// shape.
    pub(crate) fn pick<T: Copy>(self, sharp_normal_soft: [T; 3]) -> T {
        match self {
            Shape::Sharp => sharp_normal_soft[0],
            Shape::Normal => sharp_normal_soft[1],
            Shape::Soft => sharp_normal_soft[2],
        }
    }

    pub(crate) fn param_value(self) -> ParamValue {
        ParamValue::Str(self.value().into())
    }

    pub(crate) fn describe(self) -> (ParamDesc, ParamValue) {
        let desc = ParamDesc {
            id: Self::ID.into(),
            label: "Filter shape".into(),
            group: None,
            kind: ParamKind::Enum {
                options: Self::ALL
                    .iter()
                    .map(|shape| (shape.value().into(), shape.label().into()))
                    .collect(),
            },
            default: Shape::default().param_value(),
            unit: None,
            flags: ParamFlags {
                live: true,
                ..ParamFlags::default()
            },
            role: None,
        };
        (desc, self.param_value())
    }

    pub(crate) fn accept(value: &ParamValue) -> Result<Shape, PluginError> {
        value
            .as_str()
            .and_then(|wanted| Self::ALL.into_iter().find(|shape| shape.value() == wanted))
            .ok_or_else(|| PluginError::InvalidValue {
                id: Self::ID.into(),
                reason: "expected sharp, normal or soft".into(),
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes_are_set_by_name() {
        assert_eq!(
            Shape::accept(&ParamValue::Str("soft".into())),
            Ok(Shape::Soft)
        );
        assert!(Shape::accept(&ParamValue::Str("round".into())).is_err());
        assert!(Shape::accept(&ParamValue::Float(1.0)).is_err());
        let (desc, value) = Shape::Sharp.describe();
        assert_eq!(value, ParamValue::Str("sharp".into()));
        assert_eq!(desc.default, ParamValue::Str("normal".into()));
        assert_eq!(Shape::Soft.pick([1, 2, 3]), 3);
    }
}
