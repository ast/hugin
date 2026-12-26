//! The engines this server knows of, by name, and its connections to them.

use crate::link::Link;
use crate::source::Source;
use hugin_client::NetConfig;
use hugin_proto::Endpoint;
use std::collections::BTreeMap;
use std::sync::Mutex;

/// The name of the engine on this machine's per-user socket.
pub const LOCAL: &str = "local";

struct Entry {
    endpoint: Endpoint,
    source: Source,
    link: Option<Link>,
    /// Times the engine has been connected to.
    connections: u32,
}

/// An engine as listed.
#[derive(Debug, Clone, PartialEq)]
pub struct Known {
    pub name: String,
    pub endpoint: Endpoint,
    pub source: Source,
}

pub struct Registry {
    engines: Mutex<BTreeMap<String, Entry>>,
    /// The key shown to engines on other machines, and the memory of
    /// theirs.
    net: NetConfig,
}

impl Registry {
    /// A registry holding the engines named on the command line and the one
    /// on this machine's per-user socket.
    pub fn new(configured: Vec<(String, Endpoint)>) -> Registry {
        Registry::with_local(configured, Endpoint::default_unix())
    }

    /// The same, with the local engine's socket somewhere else.
    pub fn with_local(configured: Vec<(String, Endpoint)>, local: Endpoint) -> Registry {
        let mut engines = BTreeMap::new();
        engines.insert(
            LOCAL.to_string(),
            Entry {
                endpoint: local,
                source: Source::Local,
                link: None,
                connections: 0,
            },
        );
        for (name, endpoint) in configured {
            engines.insert(
                name,
                Entry {
                    endpoint,
                    source: Source::Configured,
                    link: None,
                    connections: 0,
                },
            );
        }
        Registry {
            engines: Mutex::new(engines),
            net: NetConfig::for_user(),
        }
    }

    /// Has engines on other machines met with another key and memory
    /// than the user's own.
    pub fn set_net(&mut self, net: NetConfig) {
        self.net = net;
    }

    /// How many times the engine called `name` has been connected to.
    pub fn connections(&self, name: &str) -> u32 {
        self.engines
            .lock()
            .unwrap()
            .get(name)
            .map_or(0, |entry| entry.connections)
    }

    /// Adds or updates an engine found on the network. One named on the
    /// command line keeps its endpoint.
    pub fn discovered(&self, name: &str, endpoint: Endpoint) {
        let mut engines = self.engines.lock().unwrap();
        match engines.get_mut(name) {
            Some(entry) if entry.source != Source::Discovered => {}
            Some(entry) => {
                if entry.endpoint != endpoint {
                    entry.endpoint = endpoint;
                    entry.link = None;
                }
            }
            None => {
                engines.insert(
                    name.to_string(),
                    Entry {
                        endpoint,
                        source: Source::Discovered,
                        link: None,
                        connections: 0,
                    },
                );
            }
        }
    }

    /// Forgets an engine that is no longer announced.
    pub fn lost(&self, name: &str) {
        let mut engines = self.engines.lock().unwrap();
        if engines
            .get(name)
            .is_some_and(|entry| entry.source == Source::Discovered)
        {
            engines.remove(name);
        }
    }

    /// The engines known. The local one is left out if nothing listens on
    /// its socket and there are others to choose from.
    pub fn list(&self) -> Vec<Known> {
        let engines = self.engines.lock().unwrap();
        let local_missing = engines
            .get(LOCAL)
            .is_some_and(|entry| match &entry.endpoint {
                Endpoint::Unix(path) => !path.exists(),
                Endpoint::Quic(_) => false,
            });
        engines
            .iter()
            .filter(|(name, _)| !(*name == LOCAL && local_missing && engines.len() > 1))
            .map(|(name, entry)| Known {
                name: name.clone(),
                endpoint: entry.endpoint.clone(),
                source: entry.source,
            })
            .collect()
    }

    /// Which engine a tool call means: the one named, the one at the
    /// endpoint given, or the only one there is.
    fn resolve(&self, engine: Option<&str>) -> Result<Known, String> {
        let known = self.list();
        let names = || {
            known
                .iter()
                .map(|engine| engine.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        };
        match engine {
            None => match known.as_slice() {
                [only] => Ok(only.clone()),
                _ => Err(format!(
                    "several engines are known ({}); say which with `engine`",
                    names()
                )),
            },
            Some(wanted) => {
                if let Some(found) = known.iter().find(|engine| engine.name == wanted) {
                    return Ok(found.clone());
                }
                // Not a name: an endpoint, which is then known by that.
                let endpoint: Endpoint = wanted.parse().map_err(|_| {
                    format!(
                        "no engine is called '{wanted}' (known: {}), and it is not an \
                         endpoint (unix:PATH or quic:HOST:PORT)",
                        names()
                    )
                })?;
                self.engines
                    .lock()
                    .unwrap()
                    .entry(wanted.to_string())
                    .or_insert(Entry {
                        endpoint: endpoint.clone(),
                        source: Source::Named,
                        link: None,
                        connections: 0,
                    });
                Ok(Known {
                    name: wanted.to_string(),
                    endpoint,
                    source: Source::Named,
                })
            }
        }
    }

    /// A connection to the engine a tool call means, made now if there is
    /// none or the last one has ended. Returns the engine's name with it.
    pub async fn link(&self, engine: Option<&str>) -> Result<(String, Link), String> {
        let known = self.resolve(engine)?;
        let existing = self
            .engines
            .lock()
            .unwrap()
            .get(&known.name)
            .and_then(|entry| entry.link.clone())
            .filter(|link| !link.is_closed());
        if let Some(link) = existing {
            return Ok((known.name, link));
        }
        let announced = (known.source == Source::Discovered).then_some(known.name.as_str());
        let link = Link::connect(&known.endpoint, announced, &self.net)
            .await
            .map_err(|err| format!("engine '{}': {err}", known.name))?;
        if let Some(entry) = self.engines.lock().unwrap().get_mut(&known.name) {
            entry.link = Some(link.clone());
            entry.connections += 1;
        }
        Ok((known.name, link))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quic(addr: &str) -> Endpoint {
        Endpoint::Quic(addr.to_string())
    }

    fn nowhere() -> Endpoint {
        Endpoint::Unix("/nonexistent/hugin-test.sock".into())
    }

    #[test]
    fn the_only_engine_needs_no_name() {
        let registry = Registry::with_local(Vec::new(), nowhere());
        assert_eq!(registry.resolve(None).unwrap().name, LOCAL);

        // A local socket that is not there steps aside for a configured one.
        let registry = Registry::with_local(vec![("lab".into(), quic("lab:7373"))], nowhere());
        let only = registry.resolve(None).unwrap();
        assert_eq!(
            (only.name.as_str(), only.source),
            ("lab", Source::Configured)
        );
    }

    #[test]
    fn several_engines_must_be_told_apart() {
        let registry = Registry::with_local(
            vec![
                ("lab".into(), quic("lab:7373")),
                ("roof".into(), quic("roof:7373")),
            ],
            nowhere(),
        );
        let refused = registry.resolve(None).unwrap_err();
        assert!(refused.contains("lab, roof"), "{refused}");
        assert_eq!(
            registry.resolve(Some("roof")).unwrap().endpoint,
            quic("roof:7373")
        );
        assert!(registry.resolve(Some("cellar")).is_err());
    }

    #[test]
    fn an_endpoint_serves_as_a_name() {
        let registry = Registry::with_local(Vec::new(), nowhere());
        let named = registry.resolve(Some("quic:10.0.0.7:7373")).unwrap();
        assert_eq!(named.endpoint, quic("10.0.0.7:7373"));
        assert_eq!(named.source, Source::Named);
        // And is remembered.
        assert!(
            registry
                .list()
                .iter()
                .any(|engine| engine.name == "quic:10.0.0.7:7373")
        );
    }

    #[test]
    fn discovered_engines_come_and_go() {
        let registry = Registry::with_local(vec![("lab".into(), quic("lab:7373"))], nowhere());
        registry.discovered("attic", quic("192.168.1.9:7373"));
        // An announcement does not redirect what the user configured.
        registry.discovered("lab", quic("evil:1"));
        assert_eq!(
            registry.resolve(Some("lab")).unwrap().endpoint,
            quic("lab:7373")
        );
        assert_eq!(
            registry.resolve(Some("attic")).unwrap().source,
            Source::Discovered
        );
        registry.lost("attic");
        registry.lost("lab");
        let names: Vec<String> = registry.list().into_iter().map(|e| e.name).collect();
        assert_eq!(names, ["lab"]);
    }
}
