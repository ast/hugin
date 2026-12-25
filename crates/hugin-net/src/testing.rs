//! A bad link to test against, within one process: a relay for UDP that
//! loses, delays and reorders what passes, or lets nothing through.

mod impairment;
mod relay;

pub use impairment::Impairment;
pub use relay::Relay;
