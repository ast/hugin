//! The tools by name: what clients are told of them, and the way from a
//! call's JSON to the tool and back.

use crate::context::Context;
use crate::tools::{
    benchmark, channel, device, engines, link, measure_audio, measure_spectrum, ping,
    spectrum_config, state, stats, watch,
};
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

struct Tool {
    name: &'static str,
    description: &'static str,
    schema: fn() -> Value,
}

fn schema<T: JsonSchema>() -> Value {
    serde_json::to_value(schemars::schema_for!(T)).unwrap_or_else(|_| json!({ "type": "object" }))
}

const TOOLS: &[Tool] = &[
    Tool {
        name: "engines",
        description: engines::DESCRIPTION,
        schema: schema::<engines::Args>,
    },
    Tool {
        name: "state",
        description: state::DESCRIPTION,
        schema: schema::<state::Args>,
    },
    Tool {
        name: "device",
        description: device::DESCRIPTION,
        schema: schema::<device::Args>,
    },
    Tool {
        name: "spectrum_config",
        description: spectrum_config::DESCRIPTION,
        schema: schema::<spectrum_config::Args>,
    },
    Tool {
        name: "channel",
        description: channel::DESCRIPTION,
        schema: schema::<channel::Args>,
    },
    Tool {
        name: "measure_spectrum",
        description: measure_spectrum::DESCRIPTION,
        schema: schema::<measure_spectrum::Args>,
    },
    Tool {
        name: "measure_audio",
        description: measure_audio::DESCRIPTION,
        schema: schema::<measure_audio::Args>,
    },
    Tool {
        name: "link",
        description: link::DESCRIPTION,
        schema: schema::<link::Args>,
    },
    Tool {
        name: "ping",
        description: ping::DESCRIPTION,
        schema: schema::<ping::Args>,
    },
    Tool {
        name: "stats",
        description: stats::DESCRIPTION,
        schema: schema::<stats::Args>,
    },
    Tool {
        name: "watch",
        description: watch::DESCRIPTION,
        schema: schema::<watch::Args>,
    },
    Tool {
        name: "benchmark",
        description: benchmark::DESCRIPTION,
        schema: schema::<benchmark::Args>,
    },
];

fn parse<T: DeserializeOwned>(args: Value) -> Result<T, String> {
    // No arguments at all are an empty set of them.
    let args = if args.is_null() { json!({}) } else { args };
    serde_json::from_value(args).map_err(|err| format!("bad arguments: {err}"))
}

pub struct Toolbox {
    context: Context,
}

impl Toolbox {
    pub fn new(context: Context) -> Toolbox {
        Toolbox { context }
    }

    /// Tells the tools at work that the server is closing, so that those
    /// that changed an engine for a measurement put it back.
    pub fn close(&self) {
        self.context.close();
    }

    /// The tools as `tools/list` reports them.
    pub fn list(&self) -> Value {
        TOOLS
            .iter()
            .map(|tool| {
                json!({
                    "name": tool.name,
                    "description": tool.description,
                    "inputSchema": (tool.schema)(),
                })
            })
            .collect()
    }

    /// Runs the tool `name` with `args`. The error is a sentence for the
    /// one who called.
    pub async fn call(&self, name: &str, args: Value) -> Result<Value, String> {
        let context = &self.context;
        match name {
            "engines" => engines::run(context, parse(args)?).await,
            "state" => state::run(context, parse(args)?).await,
            "device" => device::run(context, parse(args)?).await,
            "spectrum_config" => spectrum_config::run(context, parse(args)?).await,
            "channel" => channel::run(context, parse(args)?).await,
            "measure_spectrum" => measure_spectrum::run(context, parse(args)?).await,
            "measure_audio" => measure_audio::run(context, parse(args)?).await,
            "link" => link::run(context, parse(args)?).await,
            "ping" => ping::run(context, parse(args)?).await,
            "stats" => stats::run(context, parse(args)?).await,
            "watch" => watch::run(context, parse(args)?).await,
            "benchmark" => benchmark::run(context, parse(args)?).await,
            other => Err(format!("there is no tool '{other}'")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::Registry;

    #[test]
    fn every_tool_is_described_and_takes_an_object() {
        let toolbox = Toolbox::new(Context::new(std::sync::Arc::new(Registry::new(Vec::new()))));
        let list = toolbox.list();
        let tools = list.as_array().unwrap();
        assert_eq!(tools.len(), TOOLS.len());
        for tool in tools {
            let name = tool["name"].as_str().unwrap();
            assert!(tool["description"].as_str().unwrap().len() > 40, "{name}");
            assert_eq!(tool["inputSchema"]["type"], "object", "{name}");
        }
        // Arguments are explained to the caller.
        let audio = tools
            .iter()
            .find(|tool| tool["name"] == "measure_audio")
            .unwrap();
        let channel = &audio["inputSchema"]["properties"]["channel"];
        assert!(channel["description"].as_str().unwrap().contains("id"));
        assert_eq!(audio["inputSchema"]["required"], json!(["channel"]));
    }

    #[tokio::test]
    async fn bad_calls_are_answered_in_words() {
        let toolbox = Toolbox::new(Context::new(std::sync::Arc::new(Registry::new(Vec::new()))));
        let unknown = toolbox.call("launch", Value::Null).await.unwrap_err();
        assert!(unknown.contains("no tool 'launch'"));
        let typo = toolbox
            .call("state", json!({ "engin": "x" }))
            .await
            .unwrap_err();
        assert!(typo.contains("bad arguments"), "{typo}");
        let missing = toolbox.call("measure_audio", json!({})).await.unwrap_err();
        assert!(missing.contains("channel"), "{missing}");
    }
}
