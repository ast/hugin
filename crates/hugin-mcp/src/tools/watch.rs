use crate::context::Context;
use crate::json;
use hugin_proto::{ServerMsg, StateChange};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Instant;

pub const DESCRIPTION: &str = "Listens to an engine for some seconds and reports every change \
of state it announces in that time, in order, with when it came, its revision and which client \
caused it. For seeing what another client, or the engine by itself, is doing.";

/// Changes reported at most; the rest are counted.
const MAX_EVENTS: usize = 200;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Args {
    /// Engine name or endpoint. May be left out when only one engine is known.
    pub engine: Option<String>,
    /// How long to listen; 5 seconds if left out.
    pub seconds: Option<f64>,
}

fn change(change: &StateChange) -> Value {
    match change {
        StateChange::Device(device) => json!({ "device": device.as_ref().map(json::device) }),
        StateChange::Spectrum(config) => json!({ "spectrum": json::spectrum_config(config) }),
        StateChange::ChannelAdded(channel) => json!({ "channel_added": json::channel(channel) }),
        StateChange::ChannelChanged(channel) => {
            json!({ "channel_changed": json::channel(channel) })
        }
        StateChange::ChannelRemoved(id) => json!({ "channel_removed": id.0 }),
        StateChange::Location(location) => json!({ "location": json::location(location) }),
    }
}

pub async fn run(context: &Context, args: Args) -> Result<Value, String> {
    let (name, link) = context.link(args.engine.as_deref()).await?;
    let duration = super::seconds(args.seconds.unwrap_or(5.0))?;
    let mut events = link.watch()?;
    let started = Instant::now();
    let deadline = tokio::time::Instant::now() + duration;

    let (mut seen, mut total) = (Vec::new(), 0usize);
    while let Ok(event) = tokio::time::timeout_at(deadline, events.recv()).await {
        let Some(event) = event else {
            return Err("the connection to the engine was lost".into());
        };
        total += 1;
        if seen.len() == MAX_EVENTS {
            continue;
        }
        let at_s = json::rounded((event.received - started).as_secs_f64(), 3);
        seen.push(match &event.msg {
            ServerMsg::State {
                rev,
                origin,
                change: what,
            } => json!({
                "at_s": at_s,
                "revision": rev,
                "by_client": origin.map(|client| client.0),
                "change": change(what),
            }),
            ServerMsg::Gap { sub, missed } => json!({
                "at_s": at_s,
                "gap": { "subscription": sub, "missed": missed },
            }),
            _ => continue,
        });
    }
    Ok(json!({
        "engine": name,
        "listened_s": json::rounded(duration.as_secs_f64(), 3),
        "events": total,
        "shown": seen,
    }))
}
