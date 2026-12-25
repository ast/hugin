use crate::controller_msg::ControllerMsg;
use crate::{AudioPacket, EngineGone, Joined};
use crossbeam_channel::Sender;
use hugin_proto::{Access, ClientMsg, Command, ServerMsg};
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

    pub fn client_msg(&self, client: ClientId, msg: ClientMsg) -> Result<(), EngineGone> {
        self.tx
            .send(ControllerMsg::Client { client, msg })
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
    /// channel. The receiver ends when the channel is removed.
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

    pub(crate) fn shutdown(&self) {
        let _ = self.tx.send(ControllerMsg::Shutdown);
    }
}
