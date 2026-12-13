use crate::context::Context;
use crate::json;
use crate::link::Link;
use hugin_proto::{ChannelConfig, ChannelState, Command};
use hugin_types::ChannelId;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

pub const DESCRIPTION: &str = "Creates, changes or removes a receive channel of an engine. \
Actions: `add` one at `freq_hz` with a `demod` (am, usb, lsb, cw; usb if left out); `remove` it; \
move it to another `freq_hz` with `freq`; change its `demod`; set one of its demodulator's \
settings with `param` and `value` (e.g. high_cut 2400, shape \"sharp\"); or apply a filter \
`preset` by its label (e.g. \"2.4 k\"). All but `add` need the `channel` id. Answers with the \
channel as it then is.";

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Add,
    Remove,
    Freq,
    Demod,
    Param,
    Preset,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Args {
    /// Engine name or endpoint. May be left out when only one engine is known.
    pub engine: Option<String>,
    pub action: Action,
    /// The channel's id. Not for `add`.
    pub channel: Option<u32>,
    /// For `add` and `freq`: the carrier, or the suppressed carrier for
    /// sideband modes, in Hz.
    pub freq_hz: Option<f64>,
    /// For `add` and `demod`: am, usb, lsb, cw, or a full plugin id.
    pub demod: Option<String>,
    /// For `param`: the id of the setting.
    pub param: Option<String>,
    /// For `param`: the value, a number, true or false, or a string.
    pub value: Option<Value>,
    /// For `preset`: the label of the preset.
    pub preset: Option<String>,
}

/// A change to a channel that exists.
#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    Freq(f64),
    Demod(String),
    Param(String, Value),
    Preset(String),
}

fn needed<T>(value: Option<T>, name: &str, action: &str) -> Result<T, String> {
    value.ok_or_else(|| format!("`{action}` needs `{name}`"))
}

/// The channel with this id as the engine last described it.
pub async fn find(link: &Link, id: ChannelId) -> Result<ChannelState, String> {
    let (state, _) = link.state().await?;
    state
        .channels
        .into_iter()
        .find(|channel| channel.id == id)
        .ok_or_else(|| format!("there is no channel {}", id.0))
}

/// Makes a change to a channel and waits for the engine to have made it.
pub async fn apply(link: &Link, id: ChannelId, change: &Change) -> Result<(), String> {
    match change {
        Change::Freq(hz) => link.command(Command::SetChannelFreq(id, *hz)).await,
        Change::Demod(demod) => {
            link.command(Command::SetChannelDemod(id, json::demod_id(demod)))
                .await
        }
        Change::Param(param, value) => {
            let command = Command::SetChannelParam {
                channel: id,
                id: param.clone(),
                value: json::to_param_value(value)?,
            };
            link.command(command).await
        }
        Change::Preset(label) => {
            let channel = find(link, id).await?;
            let presets = link
                .welcome()
                .demods
                .iter()
                .find(|demod| demod.id == channel.demod)
                .map_or(&[][..], |demod| &demod.presets);
            // However it was typed: "2.4k" finds "2.4 k".
            let plain = |text: &str| text.replace(' ', "").to_lowercase();
            let preset = presets
                .iter()
                .find(|preset| plain(&preset.label) == plain(label))
                .ok_or_else(|| {
                    let labels: Vec<&str> = presets.iter().map(|p| p.label.as_str()).collect();
                    format!("no preset '{label}'; there are: {}", labels.join(", "))
                })?;
            for (param, value) in &preset.values {
                let command = Command::SetChannelParam {
                    channel: id,
                    id: param.clone(),
                    value: value.clone(),
                };
                link.command(command).await?;
            }
            Ok(())
        }
    }
}

/// Creates a channel and returns it.
pub async fn add(link: &Link, freq_hz: f64, demod: &str) -> Result<ChannelState, String> {
    let (before, _) = link.state().await?;
    let config = ChannelConfig {
        freq_hz,
        demod: json::demod_id(demod),
    };
    link.command(Command::CreateChannel(config)).await?;
    let (after, _) = link.state().await?;
    // Ids only grow, so the newest channel that was not there is ours.
    after
        .channels
        .into_iter()
        .filter(|channel| before.channels.iter().all(|old| old.id != channel.id))
        .max_by_key(|channel| channel.id)
        .ok_or_else(|| "the engine accepted the channel but did not announce it".to_string())
}

pub async fn run(context: &Context, args: Args) -> Result<Value, String> {
    let (name, link) = context.link(args.engine.as_deref()).await?;
    if args.action == Action::Add {
        let freq_hz = needed(args.freq_hz, "freq_hz", "add")?;
        let channel = add(&link, freq_hz, args.demod.as_deref().unwrap_or("usb")).await?;
        return Ok(json!({ "engine": name, "channel": json::channel(&channel) }));
    }

    let id = ChannelId(needed(args.channel, "channel", "this action")?);
    let change = match args.action {
        Action::Add => unreachable!("handled above"),
        Action::Remove => {
            link.command(Command::RemoveChannel(id)).await?;
            return Ok(json!({ "engine": name, "removed": id.0 }));
        }
        Action::Freq => Change::Freq(needed(args.freq_hz, "freq_hz", "freq")?),
        Action::Demod => Change::Demod(needed(args.demod, "demod", "demod")?),
        Action::Param => Change::Param(
            needed(args.param, "param", "param")?,
            needed(args.value, "value", "param")?,
        ),
        Action::Preset => Change::Preset(needed(args.preset, "preset", "preset")?),
    };
    apply(&link, id, &change).await?;
    let channel = find(&link, id).await?;
    Ok(json!({ "engine": name, "channel": json::channel(&channel) }))
}
