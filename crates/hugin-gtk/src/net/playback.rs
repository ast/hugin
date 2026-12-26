use hugin_client::AudioSink;
use hugin_proto::AudioCodec;

/// Where the network thread sends the audio it receives.
pub struct Playback {
    pub sink: AudioSink,
    /// The codec the interface subscribes with.
    pub codec: AudioCodec,
}
