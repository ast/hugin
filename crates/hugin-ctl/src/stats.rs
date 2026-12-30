//! `hugin-ctl stats`: what the engine counts about itself.

use crate::engine::Engine;
use anyhow::Result;
use clap::Args;
use hugin_proto::EngineStats;
use std::time::Duration;

#[derive(Debug, Args)]
pub struct StatsArgs {
    #[arg(long, value_name = "SECONDS")]
    seconds: Option<f64>,
}

pub async fn run(engine: &mut Engine, args: StatsArgs) -> Result<()> {
    let first = engine.stats().await?;
    match args.seconds {
        None => println!("{first:#?}"),
        Some(seconds) => {
            tokio::time::sleep(Duration::from_secs_f64(seconds.max(0.0))).await;
            let second = engine.stats().await?;
            print_rates(&first, &second);
        }
    }
    Ok(())
}

/// What changed between two statistics, per second.
fn print_rates(first: &EngineStats, second: &EngineStats) {
    let seconds = (second.uptime_us.saturating_sub(first.uptime_us)) as f64 * 1e-6;
    let (Some(before), Some(after)) = (&first.stream, &second.stream) else {
        println!("no receiver is streaming: none is started, or it is in standby");
        return;
    };
    if seconds <= 0.0 {
        return;
    }
    let per_s = |later: u64, earlier: u64| later.saturating_sub(earlier) as f64 / seconds;
    // Nanoseconds a second, as a percentage of a second.
    let percent = |later: u64, earlier: u64| per_s(later, earlier) / 1e7;
    println!(
        "samples: {:.0}/s delivered ({:.2} of the sample rate), {:.0}/s lost",
        per_s(after.delivered_samples, before.delivered_samples),
        per_s(after.delivered_samples, before.delivered_samples) / after.sample_rate,
        per_s(after.lost_samples, before.lost_samples),
    );
    for worker in &after.workers {
        let Some(earlier) = before.workers.iter().find(|w| w.name == worker.name) else {
            continue;
        };
        println!(
            "{:<12} {:5.1} % of a core, {:5.1} % busy, {:.0} samples/s dropped",
            worker.name,
            percent(worker.cpu_ns, earlier.cpu_ns),
            percent(worker.busy_ns, earlier.busy_ns),
            per_s(worker.dropped_samples, earlier.dropped_samples),
        );
    }
    for client in &second.clients {
        println!(
            "client {} '{}': {} spectrum rows and {} audio packets missed in all",
            client.id, client.name, client.spectrum_rows_missed, client.audio_packets_missed
        );
    }
}
