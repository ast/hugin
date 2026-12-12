//! The connection to the engine, on a thread of its own so that the GTK main
//! loop never waits for the network.

use hugin_client::{Client, ServerEvent};
use hugin_proto::{ClientMsg, Endpoint, MediaHeader, MediaKind, ServerMsg, SpectrumFrame, Welcome};
use tokio::sync::mpsc;

/// What the network thread tells the user interface.
#[derive(Debug)]
pub enum UiEvent {
    Connected(Box<Welcome>),
    Msg(ServerMsg),
    Spectrum(MediaHeader, SpectrumFrame),
    /// The connection is gone; the text says why.
    Disconnected(String),
}

/// Media frames the interface may have waiting before new ones are dropped.
const UI_BACKLOG: usize = 64;

/// Connects to the engine. Returns a sender for messages to the engine and
/// a receiver for what comes back.
pub fn spawn(
    endpoint: Endpoint,
) -> (
    mpsc::UnboundedSender<ClientMsg>,
    async_channel::Receiver<UiEvent>,
) {
    let (to_engine, mut outgoing) = mpsc::unbounded_channel::<ClientMsg>();
    let (to_ui, ui_events) = async_channel::bounded(UI_BACKLOG);

    std::thread::Builder::new()
        .name("hugin-net".into())
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("could not start the network runtime");
            let ended = runtime.block_on(async {
                let (mut client, welcome) = Client::connect(&endpoint, "hugin-gtk")
                    .await
                    .map_err(|err| err.to_string())?;
                let _ = to_ui.send(UiEvent::Connected(Box::new(welcome))).await;

                loop {
                    tokio::select! {
                        msg = outgoing.recv() => match msg {
                            Some(msg) => client.send(&msg).await.map_err(|err| err.to_string())?,
                            // The interface is gone.
                            None => return Ok(()),
                        },
                        event = client.recv() => match event.map_err(|err| err.to_string())? {
                            None => return Err("the engine closed the connection".to_string()),
                            Some(ServerEvent::Msg(msg)) => {
                                // Control messages are never dropped.
                                if to_ui.send(UiEvent::Msg(msg)).await.is_err() {
                                    return Ok(());
                                }
                            }
                            Some(ServerEvent::Media(header, payload)) => {
                                if header.kind == MediaKind::Spectrum
                                    && let Ok(frame) = SpectrumFrame::decode(payload)
                                {
                                    // A busy interface skips frames rather
                                    // than fall behind.
                                    let _ = to_ui.try_send(UiEvent::Spectrum(header, frame));
                                }
                            }
                        },
                    }
                }
            });
            if let Err(reason) = ended {
                let _ = to_ui.send_blocking(UiEvent::Disconnected(reason));
            }
        })
        .expect("could not start the network thread");

    (to_engine, ui_events)
}
