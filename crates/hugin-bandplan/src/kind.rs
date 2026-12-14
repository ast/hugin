use serde::{Deserialize, Serialize};

/// What a band or a station is for. How each is shown is the client's
/// business.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Amateur,
    Broadcast,
    Time,
    Beacon,
    Digital,
    Aero,
    Marine,
    Utility,
    Cb,
    /// A frequency the user has marked.
    Bookmark,
    #[default]
    Other,
}

impl Kind {
    /// The name used in files.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Amateur => "amateur",
            Kind::Broadcast => "broadcast",
            Kind::Time => "time",
            Kind::Beacon => "beacon",
            Kind::Digital => "digital",
            Kind::Aero => "aero",
            Kind::Marine => "marine",
            Kind::Utility => "utility",
            Kind::Cb => "cb",
            Kind::Bookmark => "bookmark",
            Kind::Other => "other",
        }
    }
}
