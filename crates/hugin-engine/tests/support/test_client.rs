//! A test's client: what the engine says, waited for with a limit.

use hugin_client::{Client, ServerEvent};
use hugin_proto::{
    ChannelState, ClientMsg, Command, DeviceState, EngineStats, ServerMsg, StateChange,
};
use hugin_types::DeviceArgs;
use std::ops::{Deref, DerefMut};
use std::time::Duration;

/// How long the engine may take to say something that is waited for.
const PATIENCE: Duration = Duration::from_secs(10);

/// The `req` of the commands sent here, and the ping that follows them.
const REQ: u32 = 99;
const MARK: u64 = 0x6d61726b;

/// The state changes seen while a command was carried out, in order.
pub struct Changes(pub Vec<StateChange>);

impl Changes {
    /// The channels made or changed, as each then was.
    pub fn channels(&self) -> Vec<ChannelState> {
        let channel = |change: &StateChange| match change {
            StateChange::ChannelAdded(state) | StateChange::ChannelChanged(state) => {
                Some(state.clone())
            }
            _ => None,
        };
        self.0.iter().filter_map(channel).collect()
    }

    /// The device as last told of, if it was told of at all.
    pub fn device(&self) -> Option<DeviceState> {
        let device = |change: &StateChange| match change {
            StateChange::Device(state) => Some(state.clone()),
            _ => None,
        };
        self.0.iter().rev().find_map(device).flatten()
    }
}

/// A `Client`, which it also is (`Deref`), with the waiting a test does.
pub struct TestClient(pub Client);

impl Deref for TestClient {
    type Target = Client;

    fn deref(&self) -> &Client {
        &self.0
    }
}

impl DerefMut for TestClient {
    fn deref_mut(&mut self) -> &mut Client {
        &mut self.0
    }
}

impl TestClient {
    /// The next thing the engine sends.
    pub async fn next(&mut self) -> ServerEvent {
        tokio::time::timeout(PATIENCE, self.0.recv())
            .await
            .expect("timed out waiting for the engine")
            .expect("protocol error")
            .expect("engine closed the connection")
    }

    /// The next control message, passing media by.
    pub async fn next_msg(&mut self) -> ServerMsg {
        loop {
            if let ServerEvent::Msg(msg) = self.next().await {
                return msg;
            }
        }
    }

    /// Sends a command and returns its result with every state change
    /// seen meanwhile, those it led to among them. Anything else that
    /// comes is passed by.
    ///
    /// The result may overtake the state changes, which come by another
    /// way; the answer to a ping sent after the result does not.
    pub async fn command(&mut self, cmd: Command) -> (Result<(), String>, Changes) {
        let msg = ClientMsg::Cmd { req: REQ, cmd };
        self.0.send(&msg).await.unwrap();
        let (mut result, mut changes) = (None, Vec::new());
        loop {
            match self.next_msg().await {
                ServerMsg::CmdResult {
                    req: REQ,
                    result: r,
                } => {
                    result = Some(r);
                    self.0.send(&ClientMsg::Ping(MARK)).await.unwrap();
                }
                ServerMsg::State { change, .. } => changes.push(change),
                ServerMsg::Pong(MARK) => {
                    return (result.expect("a pong before the result"), Changes(changes));
                }
                _ => {}
            }
        }
    }

    /// A command that must be carried out; the state changes as `command`
    /// gives them.
    pub async fn ok(&mut self, cmd: Command) -> Changes {
        let (result, changes) = self.command(cmd).await;
        result.expect("command refused");
        changes
    }

    /// Opens the simulated receiver and starts it.
    pub async fn start_sim(&mut self) {
        self.ok(Command::OpenDevice(DeviceArgs::new("sim"))).await;
        self.ok(Command::StartStream).await;
    }

    /// The engine's statistics.
    pub async fn stats(&mut self) -> EngineStats {
        let msg = ClientMsg::Stats { req: REQ };
        self.0.send(&msg).await.unwrap();
        loop {
            if let ServerMsg::Stats { req: REQ, stats } = self.next_msg().await {
                return *stats;
            }
        }
    }
}
