use crate::context::Context;
use crate::json::rounded;
use hugin_proto::EngineStats;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

pub const DESCRIPTION: &str = "An engine's statistics: uptime, connected clients and what each \
has missed, samples delivered and lost by the receiver, and for each DSP thread (the spectrum \
and every channel) the samples it dropped and the processor time it used. With `seconds`, \
measures over that time and gives rates instead: samples per second against the sample rate, \
and each thread's load as a percentage of one core.";

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Args {
    /// Engine name or endpoint. May be left out when only one engine is known.
    pub engine: Option<String>,
    /// Measure over this many seconds and give rates. Left out: the
    /// counters as they stand.
    pub seconds: Option<f64>,
}

fn clients(stats: &EngineStats) -> Value {
    stats
        .clients
        .iter()
        .map(|client| {
            json!({
                "id": client.id.0,
                "name": client.name,
                "spectrum_rows_missed": client.spectrum_rows_missed,
                "audio_packets_missed": client.audio_packets_missed,
            })
        })
        .collect()
}

/// The counters as they stand.
pub fn totals(stats: &EngineStats) -> Value {
    let stream = stats.stream.as_ref().map(|stream| {
        let workers: Vec<Value> = stream
            .workers
            .iter()
            .map(|worker| {
                json!({
                    "name": worker.name,
                    "dropped_samples": worker.dropped_samples,
                    "busy_s": rounded(worker.busy_ns as f64 * 1e-9, 3),
                    "cpu_s": rounded(worker.cpu_ns as f64 * 1e-9, 3),
                })
            })
            .collect();
        json!({
            "sample_rate": stream.sample_rate,
            "delivered_samples": stream.delivered_samples,
            "lost_samples": stream.lost_samples,
            "signal_s": rounded(stream.delivered_samples as f64 / stream.sample_rate, 3),
            "threads": workers,
        })
    });
    json!({
        "uptime_s": rounded(stats.uptime_us as f64 * 1e-6, 1),
        "clients": clients(stats),
        "stream": stream,
    })
}

/// What changed from `first` to `second`, per second of the engine's clock.
pub fn rates(first: &EngineStats, second: &EngineStats) -> Value {
    let seconds = second.uptime_us.saturating_sub(first.uptime_us) as f64 * 1e-6;
    let per_s = |later: u64, earlier: u64| later.saturating_sub(earlier) as f64 / seconds.max(1e-9);
    let stream = match (&first.stream, &second.stream) {
        (Some(before), Some(after)) => {
            let workers: Vec<Value> = after
                .workers
                .iter()
                .filter_map(|worker| {
                    let earlier = before.workers.iter().find(|w| w.name == worker.name)?;
                    Some(json!({
                        "name": worker.name,
                        "cpu_percent": rounded(per_s(worker.cpu_ns, earlier.cpu_ns) / 1e7, 2),
                        "busy_percent": rounded(per_s(worker.busy_ns, earlier.busy_ns) / 1e7, 2),
                        "dropped_samples_per_s":
                            rounded(per_s(worker.dropped_samples, earlier.dropped_samples), 0),
                    }))
                })
                .collect();
            let delivered = per_s(after.delivered_samples, before.delivered_samples);
            json!({
                "sample_rate": after.sample_rate,
                "delivered_samples_per_s": rounded(delivered, 0),
                "delivered_over_sample_rate": rounded(delivered / after.sample_rate, 4),
                "lost_samples_per_s": rounded(per_s(after.lost_samples, before.lost_samples), 0),
                "threads": workers,
            })
        }
        _ => Value::Null,
    };
    json!({
        "measured_s": rounded(seconds, 3),
        "clients": clients(second),
        "stream": stream,
    })
}

pub async fn run(context: &Context, args: Args) -> Result<Value, String> {
    let (name, link) = context.link(args.engine.as_deref()).await?;
    let (first, _) = link.stats().await?;
    let mut out = match args.seconds {
        None => totals(&first),
        Some(seconds) => {
            tokio::time::sleep(super::seconds(seconds)?).await;
            let (second, _) = link.stats().await?;
            rates(&first, &second)
        }
    };
    out["engine"] = json!(name);
    Ok(out)
}
