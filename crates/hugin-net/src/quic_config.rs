use crate::NetError;
use std::sync::Arc;
use std::time::Duration;

/// A packet at least this often, so that a link that has gone dead is
/// known for it even when nothing is being sent.
const KEEP_ALIVE: Duration = Duration::from_secs(2);

/// Nothing heard for this long, and the other end is taken for gone.
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(8);

/// How long a connection may take to come about, and each end to say
/// what protocol it speaks.
pub const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);

/// The same at both ends: who notices a dead link should not depend on
/// which side one happens to sit.
pub(crate) fn transport() -> Arc<quinn::TransportConfig> {
    let mut transport = quinn::TransportConfig::default();
    transport.keep_alive_interval(Some(KEEP_ALIVE));
    transport.max_idle_timeout(Some(
        IDLE_TIMEOUT
            .try_into()
            .expect("eight seconds is a valid idle timeout"),
    ));
    // The engine opens two streams for media; a client opens one for
    // control. Nothing more is expected, and little more is allowed.
    transport.max_concurrent_bidi_streams(4u32.into());
    transport.max_concurrent_uni_streams(4u32.into());
    Arc::new(transport)
}

pub(crate) fn quic(err: impl std::fmt::Display) -> NetError {
    NetError::Tls(err.to_string())
}
