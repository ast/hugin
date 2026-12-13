/// How an engine came to be known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// Named on the command line of this server.
    Configured,
    /// The per-user Unix socket on this machine.
    Local,
    /// Announced on the local network.
    Discovered,
    /// Given as an endpoint in a tool call.
    Named,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Source::Configured => "configured",
            Source::Local => "local socket",
            Source::Discovered => "mDNS",
            Source::Named => "named in a call",
        }
    }
}
