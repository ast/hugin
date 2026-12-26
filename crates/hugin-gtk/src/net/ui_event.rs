use hugin_proto::{MediaHeader, ServerMsg, SpectrumFrame, Welcome};

/// What the network thread tells the user interface.
#[derive(Debug)]
pub enum UiEvent {
    Connected(Box<Welcome>),
    Msg(ServerMsg),
    Spectrum(MediaHeader, SpectrumFrame),
    /// The level of the signal listened to, in dBFS: the strongest of
    /// the last tenth of a second.
    Level(f32),
    /// The engine is not there, and is being tried again; the text says
    /// why. `lost` when it was there before.
    Waiting {
        lost: bool,
        reason: String,
    },
    /// The engine is one not met before, and is not connected to until
    /// the user says it is to be trusted (`NetRequest::Trust`).
    UnknownEngine {
        engine: String,
        fingerprint: String,
    },
    /// There is no connection and trying again will not give one; the
    /// text says why.
    Disconnected(String),
}
