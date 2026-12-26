//! `hugin-ctl channel`: the receive channels.

use crate::engine::Engine;
use crate::param_arg::parse_param_value;
use anyhow::{Context, Result, anyhow};
use clap::Subcommand;
use hugin_proto::{ChannelConfig, ChannelState, ClientMsg, Command, ServerMsg, StateChange};
use hugin_types::{ChannelId, FilterPreset};

#[derive(Debug, Subcommand)]
pub enum ChannelAction {
    /// List the channels.
    List,
    /// Create a channel and print its id.
    Add {
        /// Frequency in Hz: the carrier, or the suppressed carrier for
        /// sideband modes.
        freq: f64,
        /// Demodulator: am, usb, lsb, cw, or a full plugin id.
        #[arg(default_value = "usb")]
        demod: String,
    },
    /// Move a channel to another frequency, in Hz.
    Freq { channel: u32, freq: f64 },
    /// Change a channel's demodulator.
    Demod { channel: u32, demod: String },
    /// Change a demodulator setting, for example `bandwidth 2400` or
    /// `shape sharp`.
    Param {
        channel: u32,
        name: String,
        /// A number, `true` or `false`, or a word.
        value: String,
    },
    /// Set a channel's filter to one of its demodulator's presets, for
    /// example `2.4k`. Without a name, lists the presets.
    Preset { channel: u32, name: Option<String> },
    /// Remove a channel.
    Remove { channel: u32 },
}

pub async fn run(engine: &mut Engine, action: ChannelAction) -> Result<()> {
    match action {
        ChannelAction::List => engine.welcome.snapshot.channels.iter().for_each(print),
        ChannelAction::Add { freq, demod } => {
            let config = ChannelConfig {
                freq_hz: freq,
                demod: demod_id(&demod),
            };
            print(&add(engine, config).await?);
        }
        ChannelAction::Freq { channel, freq } => {
            let cmd = Command::SetChannelFreq(ChannelId(channel), freq);
            engine.command(cmd).await?
        }
        ChannelAction::Demod { channel, demod } => {
            let cmd = Command::SetChannelDemod(ChannelId(channel), demod_id(&demod));
            engine.command(cmd).await?
        }
        ChannelAction::Param {
            channel,
            name,
            value,
        } => {
            let params = &state(engine, channel)?.params;
            let (desc, _) = params
                .iter()
                .find(|(desc, _)| desc.id == name)
                .ok_or_else(|| {
                    let ids: Vec<&str> = params.iter().map(|(desc, _)| desc.id.as_str()).collect();
                    anyhow!(
                        "channel {channel} has no setting '{name}'; it has {}",
                        ids.join(", ")
                    )
                })?;
            let cmd = Command::SetChannelParam {
                channel: ChannelId(channel),
                value: parse_param_value(desc, &value).map_err(|e| anyhow!(e))?,
                id: name,
            };
            engine.command(cmd).await?
        }
        ChannelAction::Preset { channel, name } => {
            let demod = &state(engine, channel)?.demod;
            let presets = engine
                .welcome
                .demods
                .iter()
                .find(|desc| desc.id == *demod)
                .map_or(Vec::new(), |desc| desc.presets.clone());
            let Some(name) = name else {
                for preset in &presets {
                    println!("{}", preset.label);
                }
                return Ok(());
            };
            let preset = find_preset(&presets, &name).with_context(|| {
                let labels: Vec<&str> =
                    presets.iter().map(|preset| preset.label.as_str()).collect();
                format!("no preset '{name}'; there are: {}", labels.join(", "))
            })?;
            for (id, value) in &preset.values {
                let cmd = Command::SetChannelParam {
                    channel: ChannelId(channel),
                    id: id.clone(),
                    value: value.clone(),
                };
                engine.command(cmd).await?;
            }
        }
        ChannelAction::Remove { channel } => {
            engine
                .command(Command::RemoveChannel(ChannelId(channel)))
                .await?
        }
    }
    Ok(())
}

/// A channel as the engine had it when the connection was made.
fn state(engine: &Engine, channel: u32) -> Result<&ChannelState> {
    engine
        .welcome
        .snapshot
        .channels
        .iter()
        .find(|state| state.id == ChannelId(channel))
        .with_context(|| format!("there is no channel {channel}"))
}

/// Creates a channel and returns it as the engine made it.
async fn add(engine: &mut Engine, config: ChannelConfig) -> Result<ChannelState> {
    const REQ: u32 = 1;
    let cmd = Command::CreateChannel(config);
    engine
        .client
        .send(&ClientMsg::Cmd { req: REQ, cmd })
        .await?;
    // The new channel is announced to everyone; ours is the one this
    // client caused. It and the command's result come in either order.
    let me = engine.welcome.client_id;
    let (mut created, mut accepted) = (None, false);
    let outcome = engine
        .answer(|msg| {
            match msg {
                ServerMsg::CmdResult { req: REQ, result } => match result {
                    Ok(()) => accepted = true,
                    Err(reason) => return Some(Err(reason)),
                },
                ServerMsg::State {
                    origin,
                    change: StateChange::ChannelAdded(channel),
                    ..
                } if origin == Some(me) => created = Some(channel),
                _ => {}
            }
            if accepted {
                created.take().map(Ok)
            } else {
                None
            }
        })
        .await?;
    outcome.map_err(|reason| anyhow!("the engine refused the command: {reason}"))
}

/// The preset with a label, however it was typed: `2.4k` finds `2.4 k`.
fn find_preset<'a>(presets: &'a [FilterPreset], name: &str) -> Option<&'a FilterPreset> {
    let plain = |text: &str| text.replace(' ', "").to_lowercase();
    presets
        .iter()
        .find(|preset| plain(&preset.label) == plain(name))
}

/// Short names stand for the built-in demodulators.
fn demod_id(name: &str) -> String {
    if name.contains('.') {
        name.to_string()
    } else {
        format!("hugin.demod.{}", name.to_lowercase())
    }
}

fn print(channel: &ChannelState) {
    println!(
        "{}  {:.0} Hz  {}  {:?}  passband {:+.0}..{:+.0} Hz",
        channel.id,
        channel.freq_hz,
        channel.demod,
        channel.status,
        channel.passband.0,
        channel.passband.1
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_by_name() {
        let presets = [
            FilterPreset {
                label: "2.4 k".into(),
                values: Vec::new(),
            },
            FilterPreset {
                label: "Wide".into(),
                values: Vec::new(),
            },
        ];
        assert_eq!(find_preset(&presets, "2.4k").unwrap().label, "2.4 k");
        assert_eq!(find_preset(&presets, "wide").unwrap().label, "Wide");
        assert!(find_preset(&presets, "3k").is_none());
    }
}
