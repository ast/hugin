use bytes::Bytes;
use hugin_proto::MediaHeader;
use std::time::Instant;

/// A media frame of a subscription, with the moment it arrived here.
#[derive(Debug, Clone)]
pub struct Media {
    pub header: MediaHeader,
    pub payload: Bytes,
    pub received: Instant,
}
