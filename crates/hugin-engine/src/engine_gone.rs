use thiserror::Error;

/// The controller thread has stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("the engine has shut down")]
pub struct EngineGone;
