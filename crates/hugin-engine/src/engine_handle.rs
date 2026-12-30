use crate::controller_msg::ControllerMsg;
use crate::{AudioPacket, EngineGone, Joined, SpectrumRow};
use crossbeam_channel::Sender;
use hugin_proto::{Access, Command, ServerMsg};
use hugin_types::{ChannelId, ClientId};
use std::sync::Arc;
use tokio::sync::{broadcast, mpsc, oneshot};

/// A cheap, cloneable way for connections to reach the controller thread.
#[derive(Debug, Clone)]
pub struct EngineHandle {
    tx: Sender<ControllerMsg>,
}

impl EngineHandle {
    pub(crate) fn new(tx: Sender<ControllerMsg>) -> Self {
        EngineHandle { tx }
    }

    /// Registers a new client, with what it may do. `direct` receives the
    /// messages addressed to this client alone, such as command results.
    pub async fn join(
        &self,
        name: String,
        access: Access,
        direct: mpsc::Sender<ServerMsg>,
    ) -> Result<Joined, EngineGone> {
        let (reply, joined) = oneshot::channel();
        self.tx
            .send(ControllerMsg::Join {
                name,
                access,
                direct,
                reply,
            })
            .map_err(|_| EngineGone)?;
        joined.await.map_err(|_| EngineGone)
    }

    /// Passes on a client's command. The answer comes to the client's
    /// `direct` queue.
    pub(crate) fn cmd(&self, client: ClientId, req: u32, cmd: Command) -> Result<(), EngineGone> {
        self.tx
            .send(ControllerMsg::Cmd { client, req, cmd })
            .map_err(|_| EngineGone)
    }

    /// Asks for the statistics on a client's behalf, answered likewise.
    pub(crate) fn stats(&self, client: ClientId, req: u32) -> Result<(), EngineGone> {
        self.tx
            .send(ControllerMsg::Stats { client, req })
            .map_err(|_| EngineGone)
    }

    pub fn leave(&self, client: ClientId) {
        let _ = self.tx.send(ControllerMsg::Leave { client });
    }

    /// Runs a command on behalf of the hosting process, for example to open
    /// a device named on the command line. The inner result is the command's.
    pub async fn command(&self, cmd: Command) -> Result<Result<(), String>, EngineGone> {
        let (reply, result) = oneshot::channel();
        self.tx
            .send(ControllerMsg::Local { cmd, reply })
            .map_err(|_| EngineGone)?;
        result.await.map_err(|_| EngineGone)
    }

    /// A channel's audio as 20 ms packets, or `None` if there is no such
    /// channel. The receiver ends when the channel is removed. Holding
    /// it is listening: the channel works, and the receiver streams, for
    /// those who do.
    pub async fn audio(
        &self,
        channel: ChannelId,
    ) -> Result<Option<broadcast::Receiver<Arc<AudioPacket>>>, EngineGone> {
        let (reply, receiver) = oneshot::channel();
        self.tx
            .send(ControllerMsg::Audio { channel, reply })
            .map_err(|_| EngineGone)?;
        receiver.await.map_err(|_| EngineGone)
    }

    /// The spectrum's rows at full resolution, for as long as a receiver
    /// streams. Asked for only by who takes them: the engine works out
    /// rows, and keeps its receiver streaming, for those who hold this.
    pub(crate) async fn rows(&self) -> Result<broadcast::Receiver<Arc<SpectrumRow>>, EngineGone> {
        let (reply, receiver) = oneshot::channel();
        self.tx
            .send(ControllerMsg::Rows { reply })
            .map_err(|_| EngineGone)?;
        receiver.await.map_err(|_| EngineGone)
    }

    pub(crate) fn shutdown(&self) {
        let _ = self.tx.send(ControllerMsg::Shutdown);
    }
}
