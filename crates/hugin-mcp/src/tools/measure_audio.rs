use super::channel::{self, Change};
use crate::context::Context;
use crate::json::{self, rounded};
use crate::measure::audio_stats::AudioStats;
use crate::measure::summary::Summary;
use hugin_client::{SAMPLE_RATE, decode_pcm16, write_wav};
use hugin_proto::{AudioCodec, MediaHeader, StreamSpec};
use hugin_types::ChannelId;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub const DESCRIPTION: &str = "Records the audio of a channel for some seconds and measures it: \
level, peak, the level of given tones (`tones_hz`) and their power against everything else (which only means something if nothing \
was changed while recording: a change of filter shape or frequency shifts a tone's phase), the \
steepest step between samples, and clicks (steps far steeper than the signal itself makes). \
Also how the 20 ms packets arrived: count, gaps in their time stamps, interruptions the engine \
flagged, and jitter. `changes` are made to the channel at given times during the recording, to \
hear what a change does: each has `at_s` and one of `param`+`value`, `preset`, `freq_hz` or \
`demod`. `wav_path` also saves the recording. The simulator's AM station at 7200000 Hz carries \
1000 Hz; its sideband signals at 7120000 (LSB) and 7180000 (USB) carry 700 and 1900 Hz.";

/// Microseconds of stream time from one audio packet to the next.
const PACKET_US: u64 = hugin_proto::AUDIO_PACKET_US;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TimedChange {
    /// When to make the change, in seconds from the start of the recording.
    pub at_s: f64,
    /// A setting of the demodulator to set, with `value`.
    pub param: Option<String>,
    pub value: Option<Value>,
    /// A filter preset to apply, by its label.
    pub preset: Option<String>,
    /// A frequency in Hz to move the channel to.
    pub freq_hz: Option<f64>,
    /// A demodulator to switch to.
    pub demod: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Args {
    /// Engine name or endpoint. May be left out when only one engine is known.
    pub engine: Option<String>,
    /// The channel's id.
    pub channel: u32,
    /// How long to record; 2 seconds if left out.
    pub seconds: Option<f64>,
    /// Frequencies in Hz of tones expected in the audio.
    #[serde(default)]
    pub tones_hz: Vec<f64>,
    /// Changes to make to the channel while recording.
    #[serde(default)]
    pub changes: Vec<TimedChange>,
    /// A file to save the recording to, as 48 kHz 16-bit mono WAV.
    pub wav_path: Option<PathBuf>,
}

impl TimedChange {
    fn change(&self) -> Result<Change, String> {
        let given = [
            self.param.is_some(),
            self.preset.is_some(),
            self.freq_hz.is_some(),
            self.demod.is_some(),
        ];
        if given.iter().filter(|given| **given).count() != 1 {
            return Err(format!(
                "the change at {} s needs exactly one of param, preset, freq_hz and demod",
                self.at_s
            ));
        }
        if let Some(param) = &self.param {
            let value = self
                .value
                .clone()
                .ok_or_else(|| format!("the change of '{param}' needs a value"))?;
            Ok(Change::Param(param.clone(), value))
        } else if let Some(preset) = &self.preset {
            Ok(Change::Preset(preset.clone()))
        } else if let Some(freq_hz) = self.freq_hz {
            Ok(Change::Freq(freq_hz))
        } else {
            Ok(Change::Demod(self.demod.clone().unwrap_or_default()))
        }
    }
}

pub async fn run(context: &Context, args: Args) -> Result<Value, String> {
    let (name, link) = context.link(args.engine.as_deref()).await?;
    let duration = super::seconds(args.seconds.unwrap_or(2.0))?;
    let id = ChannelId(args.channel);
    let before = channel::find(&link, id).await?;

    let mut changes = Vec::new();
    for timed in &args.changes {
        if !(timed.at_s >= 0.0 && timed.at_s < duration.as_secs_f64()) {
            return Err(format!(
                "the change at {} s falls outside the recording",
                timed.at_s
            ));
        }
        changes.push((Duration::from_secs_f64(timed.at_s), timed.change()?));
    }
    changes.sort_by_key(|(at, _)| *at);

    let spec = StreamSpec::Audio {
        channel: id,
        codec: AudioCodec::Pcm16,
    };
    let mut subscription = link.subscribe(spec).await?;

    // The changes are made by a task of their own, so that the recording
    // never waits for the engine's answers.
    let changer = {
        let link = link.clone();
        tokio::spawn(async move {
            let started = Instant::now();
            let mut made = Vec::new();
            for (at, change) in changes {
                tokio::time::sleep(at.saturating_sub(started.elapsed())).await;
                let sent = started.elapsed();
                let result = channel::apply(&link, id, &change).await;
                made.push((sent, format!("{change:?}"), result));
            }
            made
        })
    };

    let started = Instant::now();
    let deadline = tokio::time::Instant::now() + duration;
    let mut pcm: Vec<u8> = Vec::new();
    let (mut packets, mut flagged, mut time_gaps) = (0usize, 0usize, 0usize);
    let mut last: Option<(u64, Instant)> = None;
    let mut first_arrival = None;
    let mut intervals_ms = Vec::new();
    while let Ok(media) = tokio::time::timeout_at(deadline, subscription.next()).await {
        let Some(media) = media else {
            return Err("the connection to the engine was lost".into());
        };
        // The first packet of a subscription does not continue anything.
        if packets > 0 && media.header.flags & MediaHeader::FLAG_DISCONTINUITY != 0 {
            flagged += 1;
        }
        let t = media.header.t.as_micros();
        if let Some((previous_t, previous_arrival)) = last {
            if t != previous_t + PACKET_US {
                time_gaps += 1;
            }
            intervals_ms.push((media.received - previous_arrival).as_secs_f64() * 1e3);
        }
        first_arrival.get_or_insert(media.received);
        last = Some((t, media.received));
        packets += 1;
        pcm.extend_from_slice(&media.payload);
    }
    drop(subscription);
    let made = changer.await.map_err(|err| err.to_string())?;
    if packets == 0 {
        return Err(
            "no audio arrived; is the receiver streaming and the channel inside its band?".into(),
        );
    }

    let mut audio = Vec::with_capacity(pcm.len() / 2);
    decode_pcm16(&pcm, &mut audio);
    let stats = AudioStats::of(&audio, SAMPLE_RATE as f64, &args.tones_hz);
    // Recording time zero, on the clock the changes were timed by.
    let offset = first_arrival.map_or(0.0, |first| (first - started).as_secs_f64());

    let tones: Vec<Value> = stats
        .tones
        .iter()
        .map(|&(freq, db)| json!({ "hz": freq, "dbfs": rounded(db, 1) }))
        .collect();
    let clicks: Vec<Value> = stats
        .clicks
        .iter()
        .take(20)
        .map(|click| {
            json!({
                "at_s": rounded(click.at_s, 3),
                "step": rounded(click.step as f64, 4),
                "times_the_usual": rounded(click.ratio as f64, 1),
            })
        })
        .collect();
    let made: Vec<Value> = made
        .into_iter()
        .map(|(sent, change, result)| {
            json!({
                // In the audio's own time, to set beside the clicks.
                "at_s": rounded((sent.as_secs_f64() - offset).max(0.0), 3),
                "change": change,
                "refused": result.err(),
            })
        })
        .collect();
    let jitter = Summary::of(&intervals_ms);
    let after = channel::find(&link, id).await.ok();

    let mut out = json!({
        "engine": name,
        "channel": json::channel(&before),
        "recorded_s": rounded(stats.seconds, 3),
        "rms_dbfs": rounded(stats.rms_dbfs, 1),
        "peak": rounded(stats.peak as f64, 4),
        "dc": rounded(stats.dc, 5),
        "tones": tones,
        "tones_over_rest_db": stats.tones_to_rest_db.map(|db| rounded(db, 1)),
        "steepest_step": rounded(stats.steepest_step as f64, 4),
        "usual_steepest_step": rounded(stats.usual_step as f64, 4),
        "clicks": clicks,
        "click_count": stats.clicks.len(),
        "packets": {
            "received": packets,
            "expected": (duration.as_secs_f64() * 1e6 / PACKET_US as f64).round() as u64,
            "flagged_discontinuous": flagged,
            "gaps_in_time_stamps": time_gaps,
            "arrival_interval_ms": jitter.map(|jitter| json!({
                "mean": rounded(jitter.mean, 2),
                "spread": rounded(jitter.spread, 2),
                "max": rounded(jitter.max, 2),
            })),
        },
        "changes": made,
    });
    if !args.changes.is_empty() {
        out["channel_after"] = json!(after.as_ref().map(json::channel));
    }
    if let Some(path) = &args.wav_path {
        write_wav(path, &pcm)
            .map_err(|err| format!("could not write {}: {err}", path.display()))?;
        out["wav_path"] = json!(path.display().to_string());
    }
    Ok(out)
}
