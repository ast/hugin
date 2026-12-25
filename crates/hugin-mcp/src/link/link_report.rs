use hugin_client::LinkStats;

/// What a connection to an engine says of itself.
#[derive(Debug, Clone)]
pub struct LinkReport {
    /// The transport's measurements; `None` on this machine.
    pub stats: Option<LinkStats>,
    /// The fingerprint of the key the engine showed; `None` on this
    /// machine, where engines show none.
    pub engine_key: Option<String>,
}
