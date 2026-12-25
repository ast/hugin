use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;

/// Where the engine listens or a client connects.
///
/// Written as `unix:/path/to/socket` or `quic:host:port` (the port may be
/// left out). A bare string containing `/` is taken as a Unix socket path.
/// Between machines there is only QUIC: nothing goes over a network that
/// is not encrypted and does not know who is at the other end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Endpoint {
    Unix(PathBuf),
    /// `host:port`.
    Quic(String),
}

impl Endpoint {
    /// The per-user Unix socket: `$XDG_RUNTIME_DIR/hugin/hugind.sock`, falling
    /// back to the system temporary directory.
    pub fn default_unix() -> Endpoint {
        let base = std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        Endpoint::Unix(base.join("hugin").join("hugind.sock"))
    }
}

impl FromStr for Endpoint {
    type Err = String;

    fn from_str(s: &str) -> Result<Endpoint, String> {
        if let Some(path) = s.strip_prefix("unix:") {
            if path.is_empty() {
                return Err("empty Unix socket path".into());
            }
            Ok(Endpoint::Unix(PathBuf::from(path)))
        } else if let Some(addr) = s.strip_prefix("quic:") {
            if addr.is_empty() || addr.starts_with(':') {
                return Err(format!("QUIC endpoint '{s}' needs a host"));
            }
            // A port is what follows the last colon, unless that colon is
            // inside a bare or bracketed IPv6 address.
            let has_port = match addr.rsplit_once(':') {
                Some((host, port)) => {
                    port.parse::<u16>().is_ok() && (!host.contains(':') || host.ends_with(']'))
                }
                None => false,
            };
            Ok(Endpoint::Quic(if has_port {
                addr.to_string()
            } else {
                format!("{addr}:{}", crate::DEFAULT_PORT)
            }))
        } else if s.starts_with("tcp:") {
            Err(format!(
                "'{s}': plain TCP is gone, as it let anyone in; use quic:HOST:PORT"
            ))
        } else if s.contains('/') {
            Ok(Endpoint::Unix(PathBuf::from(s)))
        } else {
            Err(format!(
                "endpoint '{s}' must be unix:PATH or quic:HOST:PORT"
            ))
        }
    }
}

impl fmt::Display for Endpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Endpoint::Unix(path) => write!(f, "unix:{}", path.display()),
            Endpoint::Quic(addr) => write!(f, "quic:{addr}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_display() {
        let unix: Endpoint = "unix:/run/hugin.sock".parse().unwrap();
        assert_eq!(unix, Endpoint::Unix("/run/hugin.sock".into()));
        assert_eq!(unix.to_string(), "unix:/run/hugin.sock");

        let quic: Endpoint = "quic:127.0.0.1:7355".parse().unwrap();
        assert_eq!(quic, Endpoint::Quic("127.0.0.1:7355".into()));
        assert_eq!(quic.to_string(), "quic:127.0.0.1:7355");

        assert_eq!(
            "/tmp/h.sock".parse::<Endpoint>().unwrap(),
            Endpoint::Unix("/tmp/h.sock".into())
        );
        assert!("quic:".parse::<Endpoint>().is_err());
        assert!("localhost".parse::<Endpoint>().is_err());
        assert!("unix:".parse::<Endpoint>().is_err());
    }

    #[test]
    fn a_quic_endpoint_without_a_port_gets_the_usual_one() {
        for (text, addr) in [
            ("quic:shack.local", "shack.local:7373"),
            ("quic:shack.local:7000", "shack.local:7000"),
            ("quic:[fe80::1]", "[fe80::1]:7373"),
            ("quic:[fe80::1]:7000", "[fe80::1]:7000"),
        ] {
            assert_eq!(
                text.parse::<Endpoint>().unwrap(),
                Endpoint::Quic(addr.into())
            );
        }
    }

    #[test]
    fn plain_tcp_is_refused_with_what_to_use_instead() {
        let err = "tcp:shack:7373".parse::<Endpoint>().unwrap_err();
        assert!(err.contains("quic:"), "{err}");
    }
}
