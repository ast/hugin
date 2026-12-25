//! Finds engines that announce themselves on the local network by mDNS.

use crate::{DiscoveryError, FoundEngine, pick};
use hugin_proto::{Endpoint, MDNS_SERVICE};
use mdns_sd::{ResolvedService, ServiceDaemon, ServiceEvent, instance_name_unescaped};
use std::collections::HashMap;
use std::net::IpAddr;
use std::time::{Duration, Instant};

/// The search for engines on the local network. It goes on until this is
/// dropped.
pub struct Discovery {
    daemon: ServiceDaemon,
}

/// What a running search tells of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiscoveryEvent {
    Found(FoundEngine),
    /// The engine of this name announces itself no longer.
    Lost(String),
}

/// Where to reach an engine that was found. An IPv4 address if it has one:
/// those need no interface to be named.
pub fn endpoint(addresses: &[IpAddr], port: u16) -> Option<Endpoint> {
    let address = addresses
        .iter()
        .find(|address| address.is_ipv4())
        .or(addresses.first())?;
    Some(Endpoint::Quic(match address {
        IpAddr::V4(v4) => format!("{v4}:{port}"),
        IpAddr::V6(v6) => format!("[{v6}]:{port}"),
    }))
}

fn found(service: &ResolvedService) -> Option<FoundEngine> {
    let addresses: Vec<IpAddr> = service
        .addresses
        .iter()
        .map(|address| address.to_ip_addr())
        .collect();
    Some(FoundEngine {
        name: instance_name_unescaped(&service.fullname),
        endpoint: endpoint(&addresses, service.port)?,
        proto: service
            .txt_properties
            .get_property_val_str("proto")
            .and_then(|proto| proto.parse().ok()),
        fingerprint: service
            .txt_properties
            .get_property_val_str("fp")
            .map(str::to_string),
    })
}

impl Discovery {
    /// Starts searching, and tells `on_event` of what is found and what
    /// goes away, on a thread of the search's own.
    pub fn start(
        mut on_event: impl FnMut(DiscoveryEvent) + Send + 'static,
    ) -> Result<Discovery, DiscoveryError> {
        let mdns = |err: mdns_sd::Error| DiscoveryError::Mdns(err.to_string());
        let daemon = ServiceDaemon::new().map_err(mdns)?;
        let events = daemon.browse(MDNS_SERVICE).map_err(mdns)?;
        std::thread::Builder::new()
            .name("hugin-mdns".into())
            .spawn(move || {
                // The name each service was told of under.
                let mut names: HashMap<String, String> = HashMap::new();
                // Ends when the daemon is shut down.
                while let Ok(event) = events.recv() {
                    match event {
                        ServiceEvent::ServiceResolved(service) => {
                            if let Some(engine) = found(&service) {
                                names.insert(service.fullname.clone(), engine.name.clone());
                                on_event(DiscoveryEvent::Found(engine));
                            }
                        }
                        ServiceEvent::ServiceRemoved(_, fullname) => {
                            if let Some(name) = names.remove(&fullname) {
                                on_event(DiscoveryEvent::Lost(name));
                            }
                        }
                        _ => {}
                    }
                }
            })
            .map_err(|err| DiscoveryError::Mdns(err.to_string()))?;
        Ok(Discovery { daemon })
    }
}

impl Drop for Discovery {
    fn drop(&mut self) {
        let _ = self.daemon.shutdown();
    }
}

/// Engines that answer within `wait`. Blocks for that long.
pub fn discover(wait: Duration) -> Result<Vec<FoundEngine>, DiscoveryError> {
    search(wait, |_| false)
}

/// The endpoint of the engine called `name`, looked for during at most
/// `within`. Blocks until it is found or the time is up.
pub fn resolve(name: &str, within: Duration) -> Result<Endpoint, DiscoveryError> {
    // A little longer than it takes to find one, for a second of the
    // same name to show up and be refused rather than picked by chance.
    const SETTLE: Duration = Duration::from_millis(300);
    let mut first_match: Option<Instant> = None;
    let found = search(within, |engine| {
        if engine.name.eq_ignore_ascii_case(name) {
            first_match.get_or_insert_with(Instant::now);
        }
        first_match.is_some_and(|at| at.elapsed() >= SETTLE)
    })?;
    pick(&found, name)
}

/// Collects engines for `wait`, or until `enough` says so of one just
/// found or of a moment gone by (then called with the last one found).
fn search(
    wait: Duration,
    mut enough: impl FnMut(&FoundEngine) -> bool,
) -> Result<Vec<FoundEngine>, DiscoveryError> {
    let mdns = |err: mdns_sd::Error| DiscoveryError::Mdns(err.to_string());
    let daemon = ServiceDaemon::new().map_err(mdns)?;
    let events = daemon.browse(MDNS_SERVICE).map_err(mdns)?;
    let deadline = Instant::now() + wait;
    let mut engines: Vec<FoundEngine> = Vec::new();
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        match events.recv_timeout(left.min(Duration::from_millis(100))) {
            Ok(ServiceEvent::ServiceResolved(service)) => {
                if let Some(engine) = found(&service) {
                    // Told of again when its addresses change: the last
                    // word on an engine is the one kept. Two engines
                    // cannot announce themselves under one name.
                    engines.retain(|known| known.name != engine.name);
                    engines.push(engine);
                }
            }
            Ok(_) => {}
            Err(_) if events.is_disconnected() => break,
            Err(_) => {}
        }
        if engines.last().is_some_and(&mut enough) {
            break;
        }
    }
    let _ = daemon.shutdown();
    Ok(engines)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mdns_sd::ServiceInfo;

    #[test]
    fn an_ipv4_address_is_preferred() {
        let v4: IpAddr = "192.168.1.9".parse().unwrap();
        let v6: IpAddr = "fe80::1".parse().unwrap();
        assert_eq!(
            endpoint(&[v6, v4], 7373),
            Some(Endpoint::Quic("192.168.1.9:7373".into()))
        );
        assert_eq!(
            endpoint(&[v6], 7373),
            Some(Endpoint::Quic("[fe80::1]:7373".into()))
        );
        assert_eq!(endpoint(&[], 7373), None);
    }

    /// Needs multicast on a network interface, which build sandboxes and
    /// some containers do not have.
    #[test]
    #[ignore]
    fn an_announced_engine_is_found_by_name_with_what_it_says_of_itself() {
        // Announced as hugind does it.
        let announcer = ServiceDaemon::new().unwrap();
        let name = format!("test engine {}", std::process::id());
        let properties = [
            ("proto", hugin_proto::PROTO_VERSION.to_string()),
            ("fp", "SHA256:abc".into()),
        ];
        let service = ServiceInfo::new(
            MDNS_SERVICE,
            &name,
            "hugin-test.local.",
            (),
            7373,
            &properties[..],
        )
        .unwrap()
        .enable_addr_auto();
        announcer.register(service).unwrap();

        let endpoint = resolve(&name.to_uppercase(), Duration::from_secs(10)).unwrap();
        assert!(matches!(&endpoint, Endpoint::Quic(addr) if addr.ends_with(":7373")));
        let engines = discover(Duration::from_secs(3)).unwrap();
        let engine = engines.iter().find(|engine| engine.name == name).unwrap();
        assert_eq!(engine.proto, Some(hugin_proto::PROTO_VERSION));
        assert_eq!(engine.fingerprint.as_deref(), Some("SHA256:abc"));

        let err = resolve("no such engine", Duration::from_secs(1)).unwrap_err();
        assert!(matches!(err, DiscoveryError::NotFound { .. }), "{err}");
        let _ = announcer.shutdown();
    }
}
