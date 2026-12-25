use thiserror::Error;

/// Why an engine asked for by name was not arrived at.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum DiscoveryError {
    #[error("{}", not_found(name, found))]
    NotFound { name: String, found: Vec<String> },
    #[error(
        "{} engines call themselves '{name}': {}. Say which by its address, as quic:HOST:PORT",
        endpoints.len(),
        endpoints.join(", ")
    )]
    Ambiguous {
        name: String,
        endpoints: Vec<String>,
    },
    #[error(
        "the engine '{name}' speaks version {theirs} of the protocol and this program \
         version {ours}: they have to be of the same release"
    )]
    OtherProtocol {
        name: String,
        theirs: u16,
        ours: u16,
    },
    #[error("could not search the local network: {0}")]
    Mdns(String),
    #[error("this program was built without the search for engines by name; give an address")]
    Unavailable,
}

fn not_found(name: &str, found: &[String]) -> String {
    if found.is_empty() {
        format!("no engine called '{name}' was found: no engine announces itself on this network")
    } else {
        format!(
            "no engine called '{name}' was found. Those that announce themselves: {}",
            found.join(", ")
        )
    }
}

impl DiscoveryError {
    /// True when looking again would give the same answer. An engine
    /// that is not there may yet come.
    pub fn is_final(&self) -> bool {
        !matches!(
            self,
            DiscoveryError::NotFound { .. } | DiscoveryError::Mdns(_)
        )
    }
}
