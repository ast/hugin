use std::time::Duration;

/// How an engine is to behave, decided by the process that hosts it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EngineConfig {
    /// How long a streaming receiver may go without anybody taking the
    /// spectrum or a channel's audio before it is put in standby. `None`
    /// keeps it streaming whoever is or is not there.
    pub standby_after: Option<Duration>,
}

impl EngineConfig {
    /// Longer than a client is away when its connection breaks and is
    /// made again.
    pub const STANDBY_AFTER: Duration = Duration::from_secs(30);
}

impl Default for EngineConfig {
    fn default() -> Self {
        EngineConfig {
            standby_after: Some(Self::STANDBY_AFTER),
        }
    }
}
