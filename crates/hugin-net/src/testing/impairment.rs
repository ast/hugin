use std::time::Duration;

/// What a `Relay` does to the packets that pass, in both directions.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Impairment {
    /// The share of packets that vanish, 0 to 1.
    pub loss: f32,
    /// How long every packet is held.
    pub delay: Duration,
    /// Up to this much more, different for each packet: with enough of
    /// it packets overtake each other.
    pub jitter: Duration,
    /// Nothing gets through, as with a cable pulled.
    pub blackhole: bool,
}

impl Impairment {
    /// A link with nothing wrong with it.
    pub const NONE: Impairment = Impairment {
        loss: 0.0,
        delay: Duration::ZERO,
        jitter: Duration::ZERO,
        blackhole: false,
    };

    /// One that loses this share of its packets.
    pub fn loss(loss: f32) -> Impairment {
        Impairment {
            loss,
            ..Impairment::NONE
        }
    }

    /// One that lets nothing through.
    pub const BLACKHOLE: Impairment = Impairment {
        blackhole: true,
        ..Impairment::NONE
    };
}
