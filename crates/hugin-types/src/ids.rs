use serde::{Deserialize, Serialize};
use std::fmt;

macro_rules! id {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        pub struct $name(pub u32);

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.fmt(f)
            }
        }
    };
}

id!(
    /// A connected client, assigned by the engine at handshake.
    ClientId
);
id!(
    /// A receive channel inside the wideband input.
    ChannelId
);
id!(
    /// A plugin instance attached to a channel.
    PluginInstId
);
id!(
    /// A running or finished recording.
    RecordingId
);
