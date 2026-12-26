//! `hugin-ctl watch`: every message the engine sends.

use crate::engine::Engine;
use anyhow::Result;
use hugin_client::ServerEvent;

pub async fn run(engine: &mut Engine) -> Result<()> {
    println!(
        "connected as client {} at revision {}",
        engine.welcome.client_id, engine.welcome.revision
    );
    while let Some(event) = engine.client.recv().await? {
        match event {
            ServerEvent::Msg(msg) => println!("{msg:?}"),
            ServerEvent::Media(header, payload) => {
                println!("{header:?} + {} bytes", payload.len())
            }
        }
    }
    println!("engine closed the connection");
    Ok(())
}
