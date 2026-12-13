use crate::context::Context;
use crate::json;
use hugin_proto::Command;
use hugin_types::DeviceArgs;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

pub const DESCRIPTION: &str = "Controls an engine's receiver. Actions: `open` a receiver \
(`device`, e.g. \"sim\", \"sim,rate=192000,seed=3\" or \"airspyhf\"), `close` it, `start` or \
`stop` streaming, set its `center` frequency or `sample_rate` (`hz`), or set one of its own \
settings (`param` and `value`, e.g. the simulator's \"noise\" in dBFS). Answers with the \
receiver as it then is.";

#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Open,
    Close,
    Start,
    Stop,
    Center,
    SampleRate,
    Param,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Args {
    /// Engine name or endpoint. May be left out when only one engine is known.
    pub engine: Option<String>,
    pub action: Action,
    /// For `open`: the driver, with options after commas.
    pub device: Option<String>,
    /// For `center` and `sample_rate`: the frequency or rate in Hz.
    pub hz: Option<f64>,
    /// For `param`: the id of the setting.
    pub param: Option<String>,
    /// For `param`: the value, a number, true or false, or a string.
    pub value: Option<Value>,
}

fn needed<T>(value: Option<T>, name: &str, action: &str) -> Result<T, String> {
    value.ok_or_else(|| format!("`{action}` needs `{name}`"))
}

pub async fn run(context: &Context, args: Args) -> Result<Value, String> {
    let (name, link) = context.link(args.engine.as_deref()).await?;
    let command = match args.action {
        Action::Open => {
            let device: DeviceArgs = needed(args.device, "device", "open")?.parse()?;
            Command::OpenDevice(device)
        }
        Action::Close => Command::CloseDevice,
        Action::Start => Command::StartStream,
        Action::Stop => Command::StopStream,
        Action::Center => Command::SetCenter(needed(args.hz, "hz", "center")?),
        Action::SampleRate => Command::SetSampleRate(needed(args.hz, "hz", "sample_rate")?),
        Action::Param => Command::SetDeviceParam {
            id: needed(args.param, "param", "param")?,
            value: json::to_param_value(&needed(args.value, "value", "param")?)?,
        },
    };
    link.command(command).await?;
    let (state, _) = link.state().await?;
    Ok(json!({
        "engine": name,
        "device": state.device.as_ref().map(json::device),
    }))
}
