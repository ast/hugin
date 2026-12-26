use hugin_proto::Endpoint;
use std::fmt;
use std::str::FromStr;

/// The engine a user asks for: where it is, or what it is called.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineRef {
    /// At an endpoint: `unix:PATH`, `quic:HOST:PORT`, or `local` for the
    /// user's own engine on this machine.
    At(Endpoint),
    /// The one that announces itself under this name on the local
    /// network. Looked up each time it is connected to, so an engine
    /// that has got a new address is still found.
    Named(String),
}

impl EngineRef {
    /// What stands for the engine on this machine.
    pub const LOCAL: &str = "local";

    /// The text that asks for this engine again, as `FromStr` reads it:
    /// `local` for this machine's own socket, what `Display` writes for
    /// any other.
    pub fn text(&self) -> String {
        match self {
            EngineRef::At(endpoint) if *endpoint == Endpoint::default_unix() => Self::LOCAL.into(),
            other => other.to_string(),
        }
    }
}

impl FromStr for EngineRef {
    type Err = String;

    fn from_str(text: &str) -> Result<EngineRef, String> {
        let text = text.trim();
        if text.is_empty() {
            return Err("no engine was named".into());
        }
        if text == Self::LOCAL {
            return Ok(EngineRef::At(Endpoint::default_unix()));
        }
        let is_endpoint = ["unix:", "quic:", "tcp:"]
            .iter()
            .any(|scheme| text.starts_with(scheme))
            || text.contains('/');
        if is_endpoint {
            text.parse().map(EngineRef::At)
        } else {
            Ok(EngineRef::Named(text.to_string()))
        }
    }
}

impl fmt::Display for EngineRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EngineRef::At(endpoint) => endpoint.fmt(f),
            EngineRef::Named(name) => name.fmt(f),
        }
    }
}

impl From<Endpoint> for EngineRef {
    fn from(endpoint: Endpoint) -> EngineRef {
        EngineRef::At(endpoint)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_endpoint_is_told_from_a_name() {
        let at = |text: &str| EngineRef::At(text.parse().unwrap());
        assert_eq!(
            "quic:shack.local:7373".parse(),
            Ok(at("quic:shack.local:7373"))
        );
        assert_eq!("unix:/run/h.sock".parse(), Ok(at("unix:/run/h.sock")));
        assert_eq!("/run/h.sock".parse(), Ok(at("/run/h.sock")));
        assert_eq!("shack".parse(), Ok(EngineRef::Named("shack".into())));
        assert_eq!(
            "Shack in the garden".parse(),
            Ok(EngineRef::Named("Shack in the garden".into()))
        );
        assert_eq!("local".parse(), Ok(EngineRef::At(Endpoint::default_unix())));
        assert_eq!(EngineRef::At(Endpoint::default_unix()).text(), "local");
        assert_eq!(EngineRef::Named("shack".into()).text(), "shack");
    }

    #[test]
    fn what_is_neither_is_refused_with_the_reason() {
        assert!("".parse::<EngineRef>().is_err());
        assert!("quic:".parse::<EngineRef>().is_err());
        // Said to be gone, not taken for an engine called "tcp:…".
        let err = "tcp:shack:7373".parse::<EngineRef>().unwrap_err();
        assert!(err.contains("quic:"), "{err}");
    }

    #[test]
    fn it_is_written_as_it_is_read() {
        for text in ["quic:shack.local:7373", "unix:/run/h.sock", "shack"] {
            assert_eq!(text.parse::<EngineRef>().unwrap().to_string(), text);
        }
    }
}
