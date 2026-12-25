//! Finds engines that announce themselves on the local network by mDNS.

use crate::registry::Registry;
use hugin_proto::{Endpoint, MDNS_SERVICE};
use mdns_sd::{ResolvedService, ServiceDaemon, ServiceEvent, instance_name_unescaped};
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Arc;

/// The search for engines on the local network. It goes on until this is
/// dropped.
pub struct Discovery {
    daemon: ServiceDaemon,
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

fn found(registry: &Registry, names: &mut HashMap<String, String>, service: &ResolvedService) {
    let addresses: Vec<IpAddr> = service
        .addresses
        .iter()
        .map(|address| address.to_ip_addr())
        .collect();
    let Some(endpoint) = endpoint(&addresses, service.port) else {
        return;
    };
    let name = instance_name_unescaped(&service.fullname);
    registry.discovered(&name, endpoint);
    names.insert(service.fullname.clone(), name);
}

impl Discovery {
    /// Starts searching, and keeps `registry` up to date with what is
    /// found and what goes away.
    pub fn start(registry: Arc<Registry>) -> Result<Discovery, String> {
        let daemon = ServiceDaemon::new().map_err(|err| err.to_string())?;
        let events = daemon.browse(MDNS_SERVICE).map_err(|err| err.to_string())?;
        std::thread::Builder::new()
            .name("hugin-mdns".into())
            .spawn(move || {
                // The name each service was registered under here.
                let mut names: HashMap<String, String> = HashMap::new();
                // Ends when the daemon is shut down.
                while let Ok(event) = events.recv() {
                    match event {
                        ServiceEvent::ServiceResolved(service) => {
                            found(&registry, &mut names, &service)
                        }
                        ServiceEvent::ServiceRemoved(_, fullname) => {
                            if let Some(name) = names.remove(&fullname) {
                                registry.lost(&name);
                            }
                        }
                        _ => {}
                    }
                }
            })
            .map_err(|err| err.to_string())?;
        Ok(Discovery { daemon })
    }
}

impl Drop for Discovery {
    fn drop(&mut self) {
        let _ = self.daemon.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::Source;
    use mdns_sd::ServiceInfo;
    use std::time::{Duration, Instant};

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
    fn an_announced_engine_is_found_and_forgotten() {
        let nowhere = Endpoint::Unix("/nonexistent/hugin-test.sock".into());
        let registry = Arc::new(Registry::with_local(Vec::new(), nowhere));
        let _discovery = Discovery::start(Arc::clone(&registry)).unwrap();

        // Announced as hugind does it.
        let announcer = ServiceDaemon::new().unwrap();
        let name = format!("test engine {}", std::process::id());
        let properties = [("proto", "0")];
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
        let fullname = service.get_fullname().to_string();
        announcer.register(service).unwrap();

        let listed = |registry: &Registry| {
            registry
                .list()
                .into_iter()
                .find(|engine| engine.name == name)
        };
        let wait_until = |wanted: bool| {
            let started = Instant::now();
            while listed(&registry).is_some() != wanted {
                assert!(started.elapsed() < Duration::from_secs(10), "timed out");
                std::thread::sleep(Duration::from_millis(50));
            }
        };
        wait_until(true);
        let engine = listed(&registry).unwrap();
        assert_eq!(engine.source, Source::Discovered);
        assert!(matches!(&engine.endpoint, Endpoint::Quic(addr) if addr.ends_with(":7373")));

        let _ = announcer.unregister(&fullname).unwrap().recv();
        wait_until(false);
        let _ = announcer.shutdown();
    }
}
