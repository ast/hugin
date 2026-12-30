use super::channel;
use crate::context::Context;
use crate::json::rounded;
use hugin_proto::{
    AudioCodec, Command, EngineState, EngineStats, SpectrumSource, StreamSpec, StreamStats, Traces,
};
use hugin_types::DeviceArgs;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use tokio::task::JoinHandle;

pub const DESCRIPTION: &str = "Measures how fast an engine can process: runs the simulated \
receiver flat out instead of in real time, with a number of channels, and reports how many \
seconds of signal were processed per second (`speed`) and what each DSP thread cost: the share \
of one core it would need with the signal coming in real time. That share is the number to \
compare between builds and machines. The speed is set by the slowest thread in the chain, and \
that is often the simulator making the samples rather than the DSP. Takes over the engine's receiver for the run, so it refuses unless \
no receiver or the simulator is open; afterwards the simulator is opened again at the rate and centre it had, or \
the receiver closed. Channels that exist take part; those added for the run are removed. \
The run takes the spectrum and every channel's audio itself, as a viewer and a listener to each \
would: an engine makes nothing that nobody takes.";

/// How often the engine is asked how far it has got.
const POLL: Duration = Duration::from_millis(50);

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BenchChannel {
    pub freq_hz: f64,
    /// am, usb, lsb or cw.
    pub demod: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Args {
    /// Engine name or endpoint. May be left out when only one engine is known.
    pub engine: Option<String>,
    /// Seconds of signal to process; 20 if left out, at most 600.
    pub signal_seconds: Option<f64>,
    /// Sample rate of the simulated receiver: 192000, 384000, 768000 or
    /// 2400000; 768000 if left out.
    pub sample_rate: Option<f64>,
    /// Channels to add for the run. Left out: one AM channel on the
    /// simulator's broadcast station.
    pub channels: Option<Vec<BenchChannel>>,
}

/// What a stretch of the run shows: two looks at the counters.
fn report(first: (&StreamStats, Instant), last: (&StreamStats, Instant)) -> Value {
    let wall = (last.1 - first.1).as_secs_f64();
    let rate = last.0.sample_rate;
    let signal = last
        .0
        .delivered_samples
        .saturating_sub(first.0.delivered_samples) as f64
        / rate;
    let threads: Vec<Value> = last
        .0
        .workers
        .iter()
        .filter_map(|worker| {
            let earlier = first.0.workers.iter().find(|w| w.name == worker.name)?;
            let cpu = worker.cpu_ns.saturating_sub(earlier.cpu_ns) as f64 * 1e-9;
            Some(json!({
                "name": worker.name,
                // Of one core, if the signal came in real time.
                "cpu_percent_in_real_time": rounded(100.0 * cpu / signal.max(1e-9), 2),
                "cpu_s": rounded(cpu, 3),
            }))
        })
        .collect();
    json!({
        "signal_s": rounded(signal, 2),
        "wall_s": rounded(wall, 3),
        "speed": rounded(signal / wall.max(1e-9), 2),
        "sample_rate": rate,
        "lost_samples": last.0.lost_samples,
        "threads": threads,
    })
}

async fn stream_stats(link: &crate::link::Link) -> Result<(EngineStats, Instant), String> {
    let (stats, _) = link.stats().await?;
    Ok((stats, Instant::now()))
}

pub async fn run(context: &Context, args: Args) -> Result<Value, String> {
    let (name, link) = context.link(args.engine.as_deref()).await?;
    let signal_seconds = args.signal_seconds.unwrap_or(20.0);
    if !(signal_seconds > 0.0 && signal_seconds <= 600.0) {
        return Err("signal_seconds must be more than 0 and at most 600".into());
    }
    let rate = args.sample_rate.unwrap_or(768_000.0);

    let (state, _) = link.state().await?;
    let previous = state.device.clone();
    if let Some(device) = &previous
        && device.driver != "sim"
    {
        return Err(format!(
            "the engine has '{}' open; a benchmark would take it over. Close it first.",
            device.label
        ));
    }

    let samples = (signal_seconds * rate).round() as u64;
    let device = DeviceArgs::new("sim")
        .with("realtime", "false")
        .with("rate", format!("{rate}"))
        .with("samples", samples.to_string());
    link.command(Command::OpenDevice(device)).await?;

    // From here on the engine is put back as it was, whatever happens.
    let mut added = Vec::new();
    let outcome = measure(context, &link, &args, &mut added).await;

    let restored = match &previous {
        Some(device) => {
            let again = DeviceArgs::new("sim")
                .with("rate", format!("{}", device.sample_rate))
                .with("center", format!("{}", device.center_hz));
            let opened = link.command(Command::OpenDevice(again)).await;
            match (opened, device.stream.is_wanted()) {
                (Ok(()), true) => link.command(Command::StartStream).await,
                (result, _) => result,
            }
        }
        None => link.command(Command::CloseDevice).await,
    };

    let mut removed = Ok(());
    for id in added {
        removed = removed.and(link.command(Command::RemoveChannel(id)).await);
    }

    let mut out = outcome?;
    restored
        .map_err(|err| format!("the run went well, but the receiver was not put back: {err}"))?;
    removed.map_err(|err| format!("the run went well, but its channels remain: {err}"))?;
    out["engine"] = json!(name);
    Ok(out)
}

/// Adds the channels, runs the stream to its end and reports. The
/// channels it added are left in `added`, for the caller to remove.
async fn measure(
    context: &Context,
    link: &crate::link::Link,
    args: &Args,
    added: &mut Vec<hugin_types::ChannelId>,
) -> Result<Value, String> {
    let default = [BenchChannel {
        freq_hz: 7_200_000.0,
        demod: "am".into(),
    }];
    for wanted in args.channels.as_deref().unwrap_or(&default) {
        added.push(channel::add(link, wanted.freq_hz, &wanted.demod).await?.id);
    }

    // An engine makes nothing that nobody takes, so what is to be
    // measured is taken: the spectrum, and every channel's audio.
    let (state, _) = link.state().await?;
    let _takers = Takers::of(link, &state).await?;

    let mut report = run_to_the_end(context, link).await?;
    report["channels"] = json!(state.channels.len());
    Ok(report)
}

/// Tasks that take the spectrum and every channel's audio and let them
/// go, as a viewer and a listener per channel would. Dropped, they stop.
struct Takers(Vec<JoinHandle<()>>);

impl Takers {
    async fn of(link: &crate::link::Link, state: &EngineState) -> Result<Takers, String> {
        let device = state.device.as_ref().ok_or("no receiver is open")?;
        let half = device.sample_rate / 2.0;
        let mut specs = vec![StreamSpec::Spectrum {
            source: SpectrumSource::Wideband,
            f_lo: device.center_hz - half,
            f_hi: device.center_hz + half,
            bins: 1024,
            max_fps: 25,
            traces: Traces {
                max: true,
                avg: true,
                min: false,
            },
        }];
        specs.extend(state.channels.iter().map(|channel| StreamSpec::Audio {
            channel: channel.id,
            codec: AudioCodec::Pcm16,
        }));
        let mut takers = Takers(Vec::new());
        for spec in specs {
            let mut subscription = link.subscribe(spec).await?;
            takers.0.push(tokio::spawn(async move {
                while subscription.next().await.is_some() {}
            }));
        }
        Ok(takers)
    }
}

impl Drop for Takers {
    fn drop(&mut self) {
        for taker in &self.0 {
            taker.abort();
        }
    }
}

async fn run_to_the_end(context: &Context, link: &crate::link::Link) -> Result<Value, String> {
    link.command(Command::StartStream).await?;
    let mut first: Option<(StreamStats, Instant)> = None;
    let mut last: Option<(StreamStats, Instant)> = None;
    let started = Instant::now();
    loop {
        let (stats, at) = stream_stats(link).await?;
        match stats.stream {
            Some(stream) => {
                // The first look comes once samples flow, so that starting
                // up is not counted.
                if first.is_none() && stream.delivered_samples > 0 {
                    first = Some((stream.clone(), at));
                }
                last = Some((stream, at));
            }
            // The source reached its end and the engine stopped the stream.
            None => break,
        }
        if started.elapsed() > Duration::from_secs(900) {
            let _ = link.command(Command::StopStream).await;
            return Err("the run did not finish in 15 minutes".into());
        }
        tokio::select! {
            _ = tokio::time::sleep(POLL) => {}
            // The run is given up, and the caller puts the engine back.
            _ = context.closed() => {
                let _ = link.command(Command::StopStream).await;
                return Err("the server is closing; the run was given up".into());
            }
        }
    }
    match (&first, &last) {
        (Some(first), Some(last)) if last.1 > first.1 => {
            Ok(report((&first.0, first.1), (&last.0, last.1)))
        }
        _ => {
            Err("the run was over before it could be measured; ask for more signal_seconds".into())
        }
    }
}
