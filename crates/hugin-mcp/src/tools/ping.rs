use crate::context::Context;
use crate::json::rounded;
use crate::measure::summary::Summary;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

pub const DESCRIPTION: &str = "Measures how quickly an engine answers, in milliseconds: \
`connection` is a message to the engine's network task and back (the way there and back), \
`controller` a question its controller thread answers (the same way plus the wait for the \
controller, which does everything that changes state). Each over `count` tries.";

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Args {
    /// Engine name or endpoint. May be left out when only one engine is known.
    pub engine: Option<String>,
    /// Tries of each kind; 20 if left out, at most 1000.
    pub count: Option<u32>,
}

pub(crate) fn summary_ms(times_ms: &[f64]) -> Value {
    match Summary::of(times_ms) {
        None => Value::Null,
        Some(summary) => json!({
            "min": rounded(summary.min, 3),
            "median": rounded(summary.median, 3),
            "mean": rounded(summary.mean, 3),
            "p95": rounded(summary.p95, 3),
            "max": rounded(summary.max, 3),
        }),
    }
}

pub async fn run(context: &Context, args: Args) -> Result<Value, String> {
    let (name, link) = context.link(args.engine.as_deref()).await?;
    let count = args.count.unwrap_or(20).clamp(1, 1000);
    let (mut connection, mut controller) = (Vec::new(), Vec::new());
    for _ in 0..count {
        connection.push(link.ping().await?.as_secs_f64() * 1e3);
        controller.push(link.stats().await?.1.as_secs_f64() * 1e3);
    }
    Ok(json!({
        "engine": name,
        "count": count,
        "connection_ms": summary_ms(&connection),
        "controller_ms": summary_ms(&controller),
    }))
}
