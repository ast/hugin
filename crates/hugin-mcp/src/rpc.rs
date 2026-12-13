//! The Model Context Protocol as far as a server of tools needs it:
//! JSON-RPC 2.0 messages, one per line, on a pair of byte streams.

use crate::toolbox::Toolbox;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::mpsc;
use tokio::task::JoinSet;

/// Protocol revisions this server speaks, newest first. They differ in
/// things it does not use.
const VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];

const INSTRUCTIONS: &str = "Controls and measures running hugind SDR engines. Start with \
`engines` to see which there are; every other tool takes an engine's name as `engine`, which \
may be left out when there is only one. `state` shows a receiver and its channels; \
`measure_spectrum` and `measure_audio` measure what is received; `stats`, `ping` and \
`benchmark` measure the engine itself.";

/// How long calls at work get to finish once the input has ended.
const CLOSING_GRACE: Duration = Duration::from_secs(10);

const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;
const PARSE_ERROR: i64 = -32700;

fn result(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn error(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

/// The answer to a request, or `None` for what needs none.
async fn answer(toolbox: &Toolbox, message: Value) -> Option<Value> {
    let method = message.get("method")?.as_str()?.to_string();
    // A message without an id is a notification: never answered.
    let id = message.get("id").filter(|id| !id.is_null())?.clone();
    let params = message.get("params").cloned().unwrap_or(Value::Null);
    Some(match method.as_str() {
        "initialize" => {
            let asked = params.get("protocolVersion").and_then(Value::as_str);
            let version = asked
                .filter(|asked| VERSIONS.contains(asked))
                .unwrap_or(VERSIONS[0]);
            result(
                id,
                json!({
                    "protocolVersion": version,
                    "capabilities": { "tools": {} },
                    "serverInfo": { "name": "hugin", "version": env!("CARGO_PKG_VERSION") },
                    "instructions": INSTRUCTIONS,
                }),
            )
        }
        "ping" => result(id, json!({})),
        "tools/list" => result(id, json!({ "tools": toolbox.list() })),
        "tools/call" => {
            let Some(name) = params.get("name").and_then(Value::as_str) else {
                return Some(error(
                    id,
                    INVALID_PARAMS,
                    "tools/call needs the tool's name",
                ));
            };
            let args = params.get("arguments").cloned().unwrap_or(Value::Null);
            // A tool that fails has still been called: the failure is its
            // result, for the model to read.
            let (text, failed) = match toolbox.call(name, args).await {
                Ok(value) => (
                    serde_json::to_string_pretty(&value).unwrap_or_else(|_| value.to_string()),
                    false,
                ),
                Err(reason) => (reason, true),
            };
            result(
                id,
                json!({ "content": [{ "type": "text", "text": text }], "isError": failed }),
            )
        }
        other => error(id, METHOD_NOT_FOUND, &format!("unknown method '{other}'")),
    })
}

/// Serves requests read from `input`, one JSON message per line, until it
/// ends. Each request is worked on by itself, so a long measurement does
/// not hold up the others.
pub async fn serve<R, W>(input: R, mut output: W, toolbox: Arc<Toolbox>) -> std::io::Result<()>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin + Send + 'static,
{
    let (answers, mut outgoing) = mpsc::unbounded_channel::<Value>();
    let writer = tokio::spawn(async move {
        while let Some(message) = outgoing.recv().await {
            let mut line = message.to_string();
            line.push('\n');
            if output.write_all(line.as_bytes()).await.is_err() || output.flush().await.is_err() {
                return;
            }
        }
    });

    let mut calls = JoinSet::new();
    let mut lines = input.lines();
    while let Some(line) = lines.next_line().await? {
        // Those that are done need not be remembered.
        while calls.try_join_next().is_some() {}
        if line.trim().is_empty() {
            continue;
        }
        let message: Value = match serde_json::from_str(&line) {
            Ok(message) => message,
            Err(err) => {
                let _ = answers.send(error(Value::Null, PARSE_ERROR, &err.to_string()));
                continue;
            }
        };
        let (toolbox, answers) = (Arc::clone(&toolbox), answers.clone());
        calls.spawn(async move {
            if let Some(reply) = answer(&toolbox, message).await {
                let _ = answers.send(reply);
            }
        });
    }
    // The input has ended. What is still being worked on is given a
    // moment to finish, and what changed an engine for a measurement, to
    // put it back; then the answers that can still be written are.
    toolbox.close();
    let _ = tokio::time::timeout(CLOSING_GRACE, async {
        while calls.join_next().await.is_some() {}
    })
    .await;
    drop(calls);
    drop(answers);
    let _ = tokio::time::timeout(CLOSING_GRACE, writer).await;
    Ok(())
}
