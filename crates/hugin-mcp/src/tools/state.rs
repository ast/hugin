use crate::context::Context;
use crate::json;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;

pub const DESCRIPTION: &str = "The state of an engine: the receiver that is open with its \
settings, how the spectrum is computed, the channels with their demodulator, passband and \
settings, and the demodulators on offer with their filter presets.";

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Args {
    /// Engine name or endpoint. May be left out when only one engine is known.
    pub engine: Option<String>,
}

pub async fn run(context: &Context, args: Args) -> Result<Value, String> {
    let (name, link) = context.link(args.engine.as_deref()).await?;
    let (state, revision) = link.state().await?;
    let mut out = json::state(&state, revision, &link.welcome().demods);
    out["engine"] = Value::String(name);
    Ok(out)
}
