use hugin_client::EngineRef;

/// What the interface asks of the network thread.
#[derive(Debug)]
pub enum NetRequest {
    /// Leave the engine and connect to this one.
    Engine(EngineRef),
    /// The engine that was asked about (`UiEvent::UnknownEngine`) is the
    /// one meant: remember its key and connect to it. The text is the
    /// fingerprint the user was shown; nothing happens unless it is that
    /// of the key the engine being asked about showed.
    Trust(String),
}
