use gtk::glib;

/// What an action takes when it is activated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Param {
    None,
    /// A number with decimals: `d`.
    Float,
    /// A whole number: `i`.
    Int,
    /// A string: `s`.
    Text,
    /// Two strings: `(ss)`.
    TextText,
    /// A string and a whole number: `(si)`.
    TextInt,
}

impl Param {
    /// The GVariant type of the parameter.
    pub fn variant_type(self) -> Option<&'static glib::VariantTy> {
        match self {
            Param::None => None,
            Param::Float => Some(glib::VariantTy::DOUBLE),
            Param::Int => Some(glib::VariantTy::INT32),
            Param::Text => Some(glib::VariantTy::STRING),
            Param::TextText => glib::VariantTy::new("(ss)").ok(),
            Param::TextInt => glib::VariantTy::new("(si)").ok(),
        }
    }

    /// How the parameter is written in a key binding or a script, by
    /// example.
    pub fn example(self) -> &'static str {
        match self {
            Param::None => "",
            Param::Float => "(7100000.0)",
            Param::Int => "(-100)",
            Param::Text => "('usb')",
            Param::TextText => "(('shape', 'sharp'))",
            Param::TextInt => "(('high_cut', 1))",
        }
    }
}
