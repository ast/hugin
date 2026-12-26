//! `hugin-ctl engines`: the engines that announce themselves. Needs no
//! engine to be named.

use anyhow::Result;
use clap::Args;
use std::time::Duration;

#[derive(Debug, Args)]
pub struct EnginesArgs {
    /// How long to listen for answers.
    #[arg(long, default_value_t = 2.0)]
    seconds: f64,
}

/// Prints the engines that answer on the local network in time.
pub async fn run(args: EnginesArgs) -> Result<()> {
    let wait = Duration::from_secs_f64(args.seconds.clamp(0.1, 60.0));
    let mut found = tokio::task::spawn_blocking(move || hugin_client::discover(wait)).await??;
    found.sort_by(|a, b| a.name.cmp(&b.name));
    if found.is_empty() {
        println!("no engine announces itself on this network (hugind --announce does)");
        return Ok(());
    }
    for engine in found {
        let proto = match engine.proto {
            Some(proto) if proto == hugin_proto::PROTO_VERSION => format!("protocol {proto}"),
            Some(proto) => format!(
                "protocol {proto}, not this program's {}",
                hugin_proto::PROTO_VERSION
            ),
            None => "protocol not told".to_string(),
        };
        println!(
            "{}  {}  {proto}  {}",
            engine.name,
            engine.endpoint,
            engine.fingerprint.as_deref().unwrap_or("no key told")
        );
    }
    Ok(())
}
