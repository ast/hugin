//! `hugin-ctl ping`: the round-trip time to the engine.

use crate::engine::Engine;
use anyhow::Result;
use hugin_proto::{ClientMsg, ServerMsg};
use std::time::{Duration, Instant};

pub async fn run(engine: &mut Engine, count: u32) -> Result<()> {
    for seq in 0..count {
        let sent = Instant::now();
        engine.client.send(&ClientMsg::Ping(seq as u64)).await?;
        engine
            .answer(|msg| {
                matches!(msg, ServerMsg::Pong(value) if value == seq as u64).then_some(())
            })
            .await?;
        println!("pong {seq}: {:.3} ms", sent.elapsed().as_secs_f64() * 1e3);
        if seq + 1 < count {
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }
    Ok(())
}
