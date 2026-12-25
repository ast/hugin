//! The network path between an engine and its clients: who each end is,
//! and how the protocol's lanes are carried.
//!
//! Every engine and every client has a key of its own (`Identity`), made
//! the first time it is needed. A client remembers the key of each engine
//! it has met (`KnownEngines`), as ssh remembers hosts.

mod fingerprint;
mod identity;
mod known;
mod known_engines;
mod net_error;
mod public_key;

pub use fingerprint::Fingerprint;
pub use identity::Identity;
pub use known::Known;
pub use known_engines::KnownEngines;
pub use net_error::NetError;
pub use public_key::PublicKey;
