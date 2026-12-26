//! `hugin-ctl param` and `hugin-ctl location`: the receiver's settings
//! and where its antenna is.

use crate::engine::Engine;
use crate::param_arg::{parse_param_value, show_param_value};
use anyhow::{Result, anyhow};
use clap::Args;
use hugin_proto::Command;
use hugin_types::Location;

#[derive(Debug, Args)]
pub struct ParamArgs {
    id: Option<String>,
    value: Option<String>,
}

/// Lists the receiver's settings, shows one or sets it.
pub async fn param(engine: &mut Engine, args: ParamArgs) -> Result<()> {
    let device = engine
        .welcome
        .snapshot
        .device
        .as_ref()
        .ok_or_else(|| anyhow!("no receiver is open"))?;
    let Some(id) = args.id else {
        for (desc, value) in &device.params {
            let unit = desc.unit.as_deref().unwrap_or_default();
            println!(
                "{:<16} {} {unit}  ({})",
                desc.id,
                show_param_value(value),
                desc.label
            );
        }
        return Ok(());
    };
    let (desc, current) = device
        .params
        .iter()
        .find(|(desc, _)| desc.id == id)
        .ok_or_else(|| {
            let ids: Vec<&str> = device
                .params
                .iter()
                .map(|(desc, _)| desc.id.as_str())
                .collect();
            anyhow!(
                "the receiver has no setting '{id}'; it has {}",
                ids.join(", ")
            )
        })?;
    match args.value {
        None => println!("{}", show_param_value(current)),
        Some(text) => {
            let value = parse_param_value(desc, &text).map_err(|e| anyhow!(e))?;
            engine
                .command(Command::SetDeviceParam { id, value })
                .await?;
        }
    }
    Ok(())
}

/// Prints where the receiver is, or says where it is: `none` for nowhere.
pub async fn location(engine: &mut Engine, place: Option<String>) -> Result<()> {
    let Some(place) = place else {
        match engine.welcome.snapshot.location {
            Some(place) => println!("{place}"),
            None => println!("not set: hugin-ctl location 57.71,11.97, or hugind --location"),
        }
        return Ok(());
    };
    let place = match place.as_str() {
        "none" => None,
        place => Some(
            place
                .parse::<Location>()
                .map_err(|reason| anyhow!(reason))?,
        ),
    };
    engine.command(Command::SetLocation(place)).await
}
