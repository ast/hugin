//! The server as a program: spoken to over its standard input and output,
//! as an MCP client does.

use hugin_dev_sim::SimDriver;
use hugin_engine::{Engine, bind_unix, serve_unix};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

#[tokio::test(flavor = "multi_thread")]
async fn a_client_can_initialize_list_and_call() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("hugind.sock");
    let engine = Engine::start(vec![Box::new(SimDriver)], hugin_plugins::registry());
    let listener = bind_unix(&path).unwrap();
    tokio::spawn(serve_unix(listener, engine.handle()));

    let conversation = tokio::task::spawn_blocking(move || {
        let mut server = Command::new(env!("CARGO_BIN_EXE_hugin-mcp"))
            .arg("--no-discovery")
            .arg("--engine")
            .arg(format!("bench=unix:{}", path.display()))
            // No local engine to confuse matters.
            .env("XDG_RUNTIME_DIR", dir.path().join("nothing-here"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = server.stdin.take().unwrap();
        let mut output = BufReader::new(server.stdout.take().unwrap());
        let mut say = |message: Value| {
            writeln!(input, "{message}").unwrap();
            input.flush().unwrap();
        };
        let mut hear = || {
            let mut line = String::new();
            output.read_line(&mut line).unwrap();
            serde_json::from_str::<Value>(&line).unwrap_or_else(|_| panic!("not JSON: {line:?}"))
        };

        say(json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {
                "protocolVersion": "2025-03-26",
                "capabilities": {},
                "clientInfo": { "name": "test", "version": "0" },
            },
        }));
        let hello = hear();
        assert_eq!(hello["id"], 1);
        assert_eq!(hello["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(hello["result"]["serverInfo"]["name"], "hugin");
        assert!(hello["result"]["capabilities"]["tools"].is_object());

        // A notification gets no answer; the next answer is to the request
        // after it.
        say(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
        say(json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }));
        let list = hear();
        assert_eq!(list["id"], 2);
        let names: Vec<&str> = list["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|tool| tool["name"].as_str().unwrap())
            .collect();
        assert!(
            names.contains(&"measure_audio") && names.contains(&"engines"),
            "{names:?}"
        );

        say(json!({
            "jsonrpc": "2.0", "id": 3, "method": "tools/call",
            "params": { "name": "device", "arguments": { "action": "open", "device": "sim" } },
        }));
        let opened = hear();
        assert_eq!(opened["result"]["isError"], false, "{opened}");
        let text = opened["result"]["content"][0]["text"].as_str().unwrap();
        let payload: Value = serde_json::from_str(text).unwrap();
        assert_eq!(payload["engine"], "bench");
        assert_eq!(payload["device"]["driver"], "sim");

        // A tool that fails says so in words, as a result.
        say(json!({
            "jsonrpc": "2.0", "id": 4, "method": "tools/call",
            "params": { "name": "channel", "arguments": { "action": "remove", "channel": 9 } },
        }));
        let refused = hear();
        assert_eq!(refused["result"]["isError"], true);
        let reason = refused["result"]["content"][0]["text"].as_str().unwrap();
        assert!(reason.contains("no channel 9"), "{reason}");

        // What is not understood is an error of the protocol.
        say(json!({ "jsonrpc": "2.0", "id": 5, "method": "resources/list" }));
        assert_eq!(hear()["error"]["code"], -32601);
        writeln!(input, "this is not json").unwrap();
        assert_eq!(hear()["error"]["code"], -32700);

        // Closing the input ends the server.
        drop(input);
        assert!(server.wait().unwrap().success());
    });
    conversation.await.unwrap();
    drop(engine);
}
