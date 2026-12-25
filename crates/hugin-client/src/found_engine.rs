use crate::DiscoveryError;
use hugin_proto::{Endpoint, PROTO_VERSION};

/// An engine that announces itself on the local network.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundEngine {
    pub name: String,
    pub endpoint: Endpoint,
    /// The protocol version it says it speaks.
    pub proto: Option<u16>,
    /// The fingerprint of the key it says it has. Anyone on the network
    /// can say anything: it is for a person to compare, and the key an
    /// engine shows when connected to is the one that counts.
    pub fingerprint: Option<String>,
}

/// The endpoint of the engine called `name` among those found. Names are
/// compared without regard to case, as people say them.
pub fn pick(found: &[FoundEngine], name: &str) -> Result<Endpoint, DiscoveryError> {
    let mut matches: Vec<&FoundEngine> = Vec::new();
    for engine in found {
        if (engine.name.eq_ignore_ascii_case(name)
            || renamed_from(&engine.name).is_some_and(|base| base.eq_ignore_ascii_case(name)))
            && !matches.iter().any(|seen| seen.endpoint == engine.endpoint)
        {
            matches.push(engine);
        }
    }
    match matches.as_slice() {
        [] => {
            let mut found: Vec<String> = found.iter().map(|engine| engine.name.clone()).collect();
            found.sort();
            found.dedup();
            Err(DiscoveryError::NotFound {
                name: name.to_string(),
                found,
            })
        }
        [engine] => match engine.proto {
            Some(theirs) if theirs != PROTO_VERSION => Err(DiscoveryError::OtherProtocol {
                name: engine.name.clone(),
                theirs,
                ours: PROTO_VERSION,
            }),
            _ => Ok(engine.endpoint.clone()),
        },
        several => Err(DiscoveryError::Ambiguous {
            name: name.to_string(),
            endpoints: several
                .iter()
                .map(|engine| engine.endpoint.to_string())
                .collect(),
        }),
    }
}

/// The name an engine asked for when mDNS gave it `announced`: the second
/// to announce a name is told of as "NAME (2)", and is as much an engine
/// of that name as the first.
fn renamed_from(announced: &str) -> Option<&str> {
    let (base, number) = announced.strip_suffix(')')?.rsplit_once(" (")?;
    (!number.is_empty() && number.bytes().all(|b| b.is_ascii_digit())).then_some(base)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hugin_proto::PROTO_VERSION;

    fn engine(name: &str, addr: &str, proto: Option<u16>) -> FoundEngine {
        FoundEngine {
            name: name.into(),
            endpoint: Endpoint::Quic(addr.into()),
            proto,
            fingerprint: None,
        }
    }

    #[test]
    fn an_engine_is_picked_by_name_whatever_the_case() {
        let found = [
            engine("shack", "10.0.0.2:7373", Some(PROTO_VERSION)),
            engine("lab", "10.0.0.3:7373", Some(PROTO_VERSION)),
        ];
        assert_eq!(
            pick(&found, "Shack"),
            Ok(Endpoint::Quic("10.0.0.2:7373".into()))
        );
    }

    #[test]
    fn a_name_nobody_has_is_answered_with_those_there_are() {
        let found = [engine("lab", "10.0.0.3:7373", Some(PROTO_VERSION))];
        let err = pick(&found, "shack").unwrap_err();
        assert!(!err.is_final());
        let text = err.to_string();
        assert!(text.contains("shack") && text.contains("lab"), "{text}");
        let text = pick(&[], "shack").unwrap_err().to_string();
        assert!(text.contains("no engine announces itself"), "{text}");
    }

    #[test]
    fn an_engine_renamed_for_taking_anothers_name_counts_as_that_name() {
        // What mDNS does when two announce one name: the later is
        // told of as "NAME (2)".
        let found = [
            engine("shack (2)", "10.0.0.2:7373", Some(PROTO_VERSION)),
            engine("shack", "10.0.0.9:7373", Some(PROTO_VERSION)),
            engine("shack (b)", "10.0.0.7:7373", Some(PROTO_VERSION)),
        ];
        let text = pick(&found, "Shack").unwrap_err().to_string();
        assert!(
            text.contains("10.0.0.2:7373") && text.contains("10.0.0.9:7373"),
            "{text}"
        );
        assert!(!text.contains("10.0.0.7"), "{text}");
        // Asked for by the whole of its name, it is itself.
        assert_eq!(
            pick(&found, "shack (2)"),
            Ok(Endpoint::Quic("10.0.0.2:7373".into()))
        );
    }

    #[test]
    fn two_engines_of_one_name_are_not_chosen_between() {
        let found = [
            engine("shack", "10.0.0.2:7373", Some(PROTO_VERSION)),
            engine("shack", "10.0.0.9:7373", Some(PROTO_VERSION)),
        ];
        let err = pick(&found, "shack").unwrap_err();
        assert!(err.is_final());
        let text = err.to_string();
        assert!(
            text.contains("10.0.0.2:7373") && text.contains("10.0.0.9:7373"),
            "{text}"
        );
        // The same engine seen twice is one engine.
        let twice = [found[0].clone(), found[0].clone()];
        assert!(pick(&twice, "shack").is_ok());
    }

    #[test]
    fn an_engine_of_another_protocol_is_said_to_be_that() {
        let found = [engine("shack", "10.0.0.2:7373", Some(PROTO_VERSION + 1))];
        let err = pick(&found, "shack").unwrap_err();
        assert!(err.is_final());
        let text = err.to_string();
        assert!(
            text.contains(&PROTO_VERSION.to_string())
                && text.contains(&(PROTO_VERSION + 1).to_string()),
            "{text}"
        );
        // One that does not say is tried.
        assert!(pick(&[engine("old", "10.0.0.4:7373", None)], "old").is_ok());
    }
}
