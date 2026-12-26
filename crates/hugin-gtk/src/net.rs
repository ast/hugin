//! The connection to the engine, on a thread of its own so that the GTK main
//! loop never waits for the network.

mod net_request;
mod peak_level;
mod playback;
mod ui_event;
mod worker;

pub use net_request::NetRequest;
pub use playback::Playback;
pub use ui_event::UiEvent;

use hugin_client::EngineRef;
use hugin_proto::ClientMsg;
use tokio::sync::mpsc;
use worker::Worker;

/// Subscription id of the main spectrum display.
pub const SPECTRUM_SUB: u32 = 1;

/// Subscription id of the audio of the selected channel.
pub const AUDIO_SUB: u32 = 2;

/// Connects to the engine, and to it again whenever it is lost. Returns a
/// sender for messages to the engine, one for requests to the network
/// thread itself, and a receiver for what comes back. Audio goes straight
/// from the network thread to `playback`, without a detour through the
/// interface.
pub fn spawn(
    engine: EngineRef,
    playback: Option<Playback>,
) -> (
    mpsc::UnboundedSender<ClientMsg>,
    mpsc::UnboundedSender<NetRequest>,
    async_channel::Receiver<UiEvent>,
) {
    let (to_engine, outgoing) = mpsc::unbounded_channel::<ClientMsg>();
    let (to_net, requests) = mpsc::unbounded_channel::<NetRequest>();
    let (to_ui, ui_events) = async_channel::unbounded();

    std::thread::Builder::new()
        .name("hugin-net".into())
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("could not start the network runtime");
            let worker = Worker::new(outgoing, requests, to_ui.clone());
            if let Err(reason) = runtime.block_on(worker.run(engine, playback)) {
                let _ = to_ui.try_send(UiEvent::Disconnected(reason));
            }
        })
        .expect("could not start the network thread");

    (to_engine, to_net, ui_events)
}
