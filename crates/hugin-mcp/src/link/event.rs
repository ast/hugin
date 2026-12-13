use hugin_proto::ServerMsg;
use std::time::Instant;

/// Something the engine told every client, or this one unasked: a change of
/// state or a gap in a subscription. With the moment it arrived here.
#[derive(Debug, Clone)]
pub struct Event {
    pub msg: ServerMsg,
    pub received: Instant,
}
