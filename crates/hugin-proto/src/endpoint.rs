use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;

/// Where the engine listens or a client connects.
///
/// Written as `unix:/path/to/socket` or `tcp:host:port`. A bare string
/// containing `/` is taken as a Unix socket path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Endpoint {
    Unix(PathBuf),
    Tcp(String),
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
        } else if let Some(addr) = s.strip_prefix("tcp:") {
            if !addr.contains(':') {
                return Err(format!("TCP endpoint '{addr}' needs host:port"));
            }
            Ok(Endpoint::Tcp(addr.to_string()))
        } else if s.contains('/') {
            Ok(Endpoint::Unix(PathBuf::from(s)))
        } else {
            Err(format!("endpoint '{s}' must be unix:PATH or tcp:HOST:PORT"))
        }
    }
}

impl fmt::Display for Endpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Endpoint::Unix(path) => write!(f, "unix:{}", path.display()),
            Endpoint::Tcp(addr) => write!(f, "tcp:{addr}"),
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

        let tcp: Endpoint = "tcp:127.0.0.1:7355".parse().unwrap();
        assert_eq!(tcp, Endpoint::Tcp("127.0.0.1:7355".into()));
        assert_eq!(tcp.to_string(), "tcp:127.0.0.1:7355");

        assert_eq!(
            "/tmp/h.sock".parse::<Endpoint>().unwrap(),
            Endpoint::Unix("/tmp/h.sock".into())
        );
        assert!("tcp:localhost".parse::<Endpoint>().is_err());
        assert!("localhost".parse::<Endpoint>().is_err());
        assert!("unix:".parse::<Endpoint>().is_err());
    }
}
