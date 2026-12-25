use crate::context::Context;
use crate::json::rounded;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

pub const DESCRIPTION: &str = "Says how the network link to an engine is doing, as its \
transport measures it: the round-trip time, packets sent and lost since this connection \
was made, and the congestion window. `link` is null for an engine on this machine, where \
there is no network between. `connections` counts how many times the engine has been \
connected to: more than one means it was lost and found again. `engine_key` is the \
fingerprint of the key the engine showed.";

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Args {
    /// Engine name or endpoint. May be left out when only one engine is known.
    pub engine: Option<String>,
}

pub async fn run(context: &Context, args: Args) -> Result<Value, String> {
    let (name, link) = context.link(args.engine.as_deref()).await?;
    let report = link.link_report().await?;
    let stats = report.stats.map(|stats| {
        let lost_percent = if stats.sent_packets == 0 {
            0.0
        } else {
            stats.lost_packets as f64 * 100.0 / stats.sent_packets as f64
        };
        json!({
            "rtt_ms": rounded(stats.rtt.as_secs_f64() * 1e3, 3),
            "sent_packets": stats.sent_packets,
            "lost_packets": stats.lost_packets,
            "lost_percent": rounded(lost_percent, 2),
            "congestion_window_bytes": stats.congestion_window,
        })
    });
    Ok(json!({
        "engine": name,
        "transport": if report.engine_key.is_some() { "quic" } else { "unix" },
        "engine_key": report.engine_key,
        "connections": context.registry.connections(&name),
        "link": stats,
    }))
}
