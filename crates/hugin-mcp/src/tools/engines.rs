use crate::context::Context;
use hugin_proto::PROTO_VERSION;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Duration;

pub const DESCRIPTION: &str = "Lists the hugind engines this server knows of: the one on this \
machine's socket, those named when the server was started, and those announced on the local \
network by mDNS. Tries each and says whether it answers, its version, and what receiver it has \
open. Other tools take one of these names, or an endpoint, as `engine`.";

/// How long an engine gets to answer before it is listed as unreachable.
const TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Args {}

pub async fn run(context: &Context, _args: Args) -> Result<Value, String> {
    let mut engines = Vec::new();
    for known in context.registry.list() {
        let mut entry = json!({
            "name": known.name,
            "endpoint": known.endpoint.to_string(),
            "source": known.source.as_str(),
        });
        let fields = entry.as_object_mut().expect("just built as an object");
        match tokio::time::timeout(TIMEOUT, context.link(Some(&known.name))).await {
            Ok(Ok((_, link))) => {
                let welcome = link.welcome();
                fields.insert("reachable".into(), json!(true));
                fields.insert("version".into(), json!(welcome.engine_version));
                if let Ok((state, _)) = link.state().await {
                    let device = state.device.as_ref().map(|device| {
                        json!({
                            "label": device.label,
                            "center_hz": device.center_hz,
                            "sample_rate": device.sample_rate,
                            "stream": device.stream.to_string(),
                        })
                    });
                    fields.insert("device".into(), json!(device));
                    fields.insert("channels".into(), json!(state.channels.len()));
                }
            }
            Ok(Err(reason)) => {
                fields.insert("reachable".into(), json!(false));
                fields.insert("reason".into(), json!(reason));
            }
            Err(_) => {
                fields.insert("reachable".into(), json!(false));
                fields.insert("reason".into(), json!("no answer in time"));
            }
        }
        engines.push(entry);
    }
    Ok(json!({ "protocol": PROTO_VERSION, "engines": engines }))
}
