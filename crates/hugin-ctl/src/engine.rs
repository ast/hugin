//! The engine a command is carried out on: the connection, and the
//! questions every subcommand asks over it.

use anyhow::{Context, Result, bail};
use bytes::Bytes;
use hugin_client::{Client, EngineRef, NetConfig, ServerEvent};
use hugin_proto::{
    ClientMsg, Command, Endpoint, EngineStats, MediaHeader, MediaKind, ServerMsg, StreamSpec,
    Welcome,
};
use std::time::Duration;
use tokio::time::Instant;

/// How long an engine named by what it announces is looked for.
const LOOKUP: Duration = Duration::from_secs(3);
/// How long an answer is waited for.
const ANSWER: Duration = Duration::from_secs(10);
/// How long a stream may be silent.
const SILENCE: Duration = Duration::from_secs(5);

pub struct Engine {
    pub client: Client,
    /// What the engine said of itself when the connection was made.
    pub welcome: Welcome,
}

impl Engine {
    /// Connects to `engine`, or to the user's own on this machine.
    pub async fn connect(engine: Option<EngineRef>, accept_new: bool) -> Result<Engine> {
        let engine = engine.unwrap_or_else(|| EngineRef::At(Endpoint::default_unix()));
        let config = NetConfig {
            accept_new,
            ..NetConfig::for_user()
        };
        let (client, welcome) = Client::connect_to(&engine, "hugin-ctl", LOOKUP, &config).await?;
        if client.met_now()
            && let Some(key) = client.engine_key()
        {
            // Said once, as ssh says it of a host it has not met.
            eprintln!(
                "hugin-ctl: met the engine at {engine} for the first time; its key is {} and is now remembered",
                key.fingerprint()
            );
        }
        Ok(Engine { client, welcome })
    }

    /// Sends one command and waits for its result.
    pub async fn command(&mut self, cmd: Command) -> Result<()> {
        const REQ: u32 = 1;
        self.client.send(&ClientMsg::Cmd { req: REQ, cmd }).await?;
        let result = self
            .answer(|msg| match msg {
                ServerMsg::CmdResult { req: REQ, result } => Some(result),
                _ => None,
            })
            .await?;
        match result {
            Ok(()) => Ok(()),
            Err(reason) => bail!("the engine refused the command: {reason}"),
        }
    }

    pub async fn stats(&mut self) -> Result<EngineStats> {
        const REQ: u32 = 1;
        self.client.send(&ClientMsg::Stats { req: REQ }).await?;
        self.answer(|msg| match msg {
            ServerMsg::Stats { req: REQ, stats } => Some(*stats),
            _ => None,
        })
        .await
    }

    /// Reads control messages, media frames skipped, until `wanted` finds
    /// its answer in one. An engine that does not answer is not waited for
    /// for ever.
    pub async fn answer<T>(&mut self, mut wanted: impl FnMut(ServerMsg) -> Option<T>) -> Result<T> {
        let deadline = Instant::now() + ANSWER;
        loop {
            let event = tokio::time::timeout_at(deadline, self.client.recv())
                .await
                .context("the engine did not answer within 10 seconds")??
                .context("the engine closed the connection")?;
            if let ServerEvent::Msg(msg) = event
                && let Some(answer) = wanted(msg)
            {
                return Ok(answer);
            }
        }
    }

    pub async fn subscribe(&mut self, sub: u32, spec: StreamSpec) -> Result<()> {
        self.client
            .send(&ClientMsg::Subscribe { sub, spec })
            .await?;
        Ok(())
    }

    /// The next frame of a subscription. `silent` says what a stream that
    /// has stopped coming is missing.
    pub async fn next_media(
        &mut self,
        sub: u32,
        kind: MediaKind,
        silent: &'static str,
    ) -> Result<(MediaHeader, Bytes)> {
        loop {
            let event = tokio::time::timeout(SILENCE, self.client.recv())
                .await
                .context(silent)??
                .context("the engine closed the connection")?;
            match event {
                ServerEvent::Msg(ServerMsg::SubResult {
                    sub: refused,
                    result: Err(reason),
                }) if refused == sub => bail!("the engine refused the subscription: {reason}"),
                ServerEvent::Media(header, payload) if header.sub == sub && header.kind == kind => {
                    return Ok((header, payload));
                }
                _ => {}
            }
        }
    }
}
