use anyhow::{Context, Result};
use hugin_net::PublicKey;
use hugin_proto::{MDNS_SERVICE, PROTO_VERSION};
use mdns_sd::{ServiceDaemon, ServiceInfo};

/// The engine made known on the local network by mDNS, so that clients can
/// find it without being told its address. Dropping it withdraws the
/// announcement.
///
/// What is announced is a port that for now takes commands from anyone
/// who can reach it, so this is only done when asked for.
pub struct Announcement {
    daemon: ServiceDaemon,
    fullnames: Vec<String>,
}

impl Announcement {
    /// Announces an engine called `name` listening on each of `ports`, on
    /// every network interface of this machine.
    ///
    /// `key` is the engine's own, told as a fingerprint so that a person
    /// can compare. It is a hint: whoever answers under the name can say
    /// anything, and a client trusts only the key it sees in the handshake.
    pub fn start(name: &str, ports: &[u16], key: Option<PublicKey>) -> Result<Announcement> {
        let daemon = ServiceDaemon::new().context("could not start mDNS")?;
        let host = format!("{}.local.", hostname());
        let mut properties = vec![
            ("proto", PROTO_VERSION.to_string()),
            ("version", env!("CARGO_PKG_VERSION").to_string()),
        ];
        if let Some(key) = key {
            properties.push(("fp", key.fingerprint().to_string()));
        }
        let mut fullnames = Vec::new();
        for (index, &port) in ports.iter().enumerate() {
            // Several ports of one engine are told apart by a number.
            let instance = if index == 0 {
                name.to_string()
            } else {
                format!("{name} ({})", index + 1)
            };
            // No addresses of our own choosing: whatever the interfaces
            // have, also when they change.
            let service =
                ServiceInfo::new(MDNS_SERVICE, &instance, &host, (), port, &properties[..])
                    .context("could not describe the service for mDNS")?
                    .enable_addr_auto();
            fullnames.push(service.get_fullname().to_string());
            daemon
                .register(service)
                .context("could not announce the engine by mDNS")?;
        }
        Ok(Announcement { daemon, fullnames })
    }
}

impl Drop for Announcement {
    fn drop(&mut self) {
        // Saying goodbye lets clients forget the engine at once. Each call
        // answers on a channel; waiting for the answer gives the daemon
        // time to send before the process ends.
        for fullname in &self.fullnames {
            if let Ok(done) = self.daemon.unregister(fullname) {
                let _ = done.recv_timeout(std::time::Duration::from_millis(500));
            }
        }
        if let Ok(done) = self.daemon.shutdown() {
            let _ = done.recv_timeout(std::time::Duration::from_millis(500));
        }
    }
}

/// This machine's name, without a domain.
pub fn hostname() -> String {
    nix::unistd::gethostname()
        .ok()
        .and_then(|name| name.into_string().ok())
        .and_then(|name| name.split('.').next().map(str::to_string))
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "hugin".to_string())
}
