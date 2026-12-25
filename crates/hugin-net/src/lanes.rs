use hugin_proto::Frame;
use tokio::sync::mpsc;

/// What an engine sends a client, in three queues that do not wait for
/// each other. Each is bounded: what to do when one is full is for the
/// engine to say, lane by lane.
///
/// When the last sender of `control` is dropped the connection is closed,
/// after what is in that queue has been sent.
#[derive(Debug, Clone)]
pub struct Lanes {
    /// Answers and state changes: in order, never dropped.
    pub control: mpsc::Sender<Frame>,
    /// Spectrum rows: worth nothing late.
    pub spectrum: mpsc::Sender<Frame>,
    /// Audio packets: worth nothing late, and not to wait behind spectrum.
    pub audio: mpsc::Sender<Frame>,
}

/// The other ends of the queues, for the tasks that write to the transport.
pub(crate) struct LaneQueues {
    pub(crate) control: mpsc::Receiver<Frame>,
    pub(crate) spectrum: mpsc::Receiver<Frame>,
    pub(crate) audio: mpsc::Receiver<Frame>,
}

impl Lanes {
    pub const CONTROL_QUEUE: usize = 256;
    /// Rows a client may be behind before it starts to miss them.
    pub const SPECTRUM_QUEUE: usize = 4;
    /// Audio packets of 20 ms that may wait for the transport.
    pub const AUDIO_QUEUE: usize = 10;

    pub(crate) fn new() -> (Lanes, LaneQueues) {
        let (control, control_rx) = mpsc::channel(Self::CONTROL_QUEUE);
        let (spectrum, spectrum_rx) = mpsc::channel(Self::SPECTRUM_QUEUE);
        let (audio, audio_rx) = mpsc::channel(Self::AUDIO_QUEUE);
        (
            Lanes {
                control,
                spectrum,
                audio,
            },
            LaneQueues {
                control: control_rx,
                spectrum: spectrum_rx,
                audio: audio_rx,
            },
        )
    }
}
