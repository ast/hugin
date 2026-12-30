//! The tools, called as a client would call them, against an engine running
//! the simulated receiver.

use hugin_dev_sim::SimDriver;
use hugin_engine::{Engine, bind_unix, serve_unix};
use hugin_mcp::context::Context;
use hugin_mcp::registry::Registry;
use hugin_mcp::toolbox::Toolbox;
use hugin_proto::Endpoint;
use serde_json::{Value, json};
use tempfile::TempDir;

struct Bench {
    toolbox: Toolbox,
    dir: TempDir,
    _engine: Engine,
}

/// An engine on a socket of its own, known to the tools as "bench".
fn bench() -> Bench {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("hugind.sock");
    let engine = Engine::start(vec![Box::new(SimDriver)], hugin_plugins::registry());
    let listener = bind_unix(&path).unwrap();
    tokio::spawn(serve_unix(listener, engine.handle()));
    let nowhere = Endpoint::Unix(dir.path().join("no-such.sock"));
    let registry = Registry::with_local(vec![("bench".into(), Endpoint::Unix(path))], nowhere);
    Bench {
        toolbox: Toolbox::new(Context::new(std::sync::Arc::new(registry))),
        dir,
        _engine: engine,
    }
}

impl Bench {
    async fn call(&self, tool: &str, args: Value) -> Value {
        self.toolbox
            .call(tool, args)
            .await
            .unwrap_or_else(|err| panic!("{tool} failed: {err}"))
    }

    /// Opens the simulator and starts it.
    async fn start(&self) {
        self.call("device", json!({ "action": "open", "device": "sim" }))
            .await;
        let started = self.call("device", json!({ "action": "start" })).await;
        assert_eq!(started["device"]["stream"], "streaming");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn engines_are_listed_with_what_they_run() {
    let bench = bench();
    let idle = bench.call("engines", json!({})).await;
    let engines = idle["engines"].as_array().unwrap();
    // The local socket that is not there steps aside.
    assert_eq!(engines.len(), 1);
    assert_eq!(engines[0]["name"], "bench");
    assert_eq!(engines[0]["reachable"], true);
    assert_eq!(engines[0]["device"], Value::Null);

    bench.start().await;
    let running = bench.call("engines", json!({})).await;
    assert_eq!(running["engines"][0]["device"]["sample_rate"], 768_000.0);

    // An engine that is not there is said to be so, with the reason.
    let gone = bench
        .toolbox
        .call("state", json!({ "engine": "unix:/nonexistent/x.sock" }))
        .await
        .unwrap_err();
    assert!(gone.contains("/nonexistent/x.sock"), "{gone}");
    let listed = bench.call("engines", json!({})).await;
    let unreachable = listed["engines"]
        .as_array()
        .unwrap()
        .iter()
        .find(|engine| engine["name"] == "unix:/nonexistent/x.sock")
        .unwrap();
    assert_eq!(unreachable["reachable"], false);
}

#[tokio::test(flavor = "multi_thread")]
async fn state_follows_what_the_tools_change() {
    let bench = bench();
    bench.start().await;
    let state = bench.call("state", json!({ "engine": "bench" })).await;
    assert_eq!(state["device"]["driver"], "sim");
    assert_eq!(state["channels"], json!([]));
    let names: Vec<&str> = state["demodulators"]
        .as_array()
        .unwrap()
        .iter()
        .map(|demod| demod["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["AM", "USB", "LSB", "CW"]);

    let added = bench
        .call(
            "channel",
            json!({ "action": "add", "freq_hz": 7_180_000.0 }),
        )
        .await;
    let id = added["channel"]["id"].as_u64().unwrap();
    assert_eq!(added["channel"]["demod"], "hugin.demod.usb");
    assert_eq!(added["channel"]["passband_hz"], json!([150.0, 2850.0]));

    let preset = bench
        .call(
            "channel",
            json!({ "action": "preset", "channel": id, "preset": "2.4k" }),
        )
        .await;
    assert_eq!(preset["channel"]["passband_hz"], json!([200.0, 2600.0]));
    let sharp = bench
        .call(
            "channel",
            json!({ "action": "param", "channel": id, "param": "shape", "value": "sharp" }),
        )
        .await;
    let shape = sharp["channel"]["params"]
        .as_array()
        .unwrap()
        .iter()
        .find(|param| param["id"] == "shape")
        .unwrap();
    assert_eq!(shape["value"], "sharp");
    assert_eq!(shape["options"], json!(["sharp", "normal", "soft"]));

    let moved = bench
        .call(
            "channel",
            json!({ "action": "demod", "channel": id, "demod": "lsb" }),
        )
        .await;
    assert_eq!(moved["channel"]["demod"], "hugin.demod.lsb");

    // The engine's own words come back when it refuses.
    let refused = bench
        .toolbox
        .call(
            "channel",
            json!({ "action": "preset", "channel": id, "preset": "9 k" }),
        )
        .await
        .unwrap_err();
    assert!(refused.contains("there are: 1.8 k"), "{refused}");
    let refused = bench
        .toolbox
        .call("device", json!({ "action": "sample_rate", "hz": 12345.0 }))
        .await
        .unwrap_err();
    assert!(!refused.is_empty());

    let config = bench
        .call(
            "spectrum_config",
            json!({ "fft_size": 65536, "window": "blackman_harris" }),
        )
        .await;
    assert_eq!(config["spectrum"]["fft_size"], 65536);
    assert_eq!(config["spectrum"]["window"], "BlackmanHarris");
    assert_eq!(config["spectrum"]["rows_per_s"], 20.0);

    let removed = bench
        .call("channel", json!({ "action": "remove", "channel": id }))
        .await;
    assert_eq!(removed["removed"], id);
    assert_eq!(bench.call("state", json!({})).await["channels"], json!([]));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_spectrum_shows_the_simulated_band() {
    let bench = bench();
    // Without a stream there is nothing to measure.
    let idle = bench.toolbox.call("measure_spectrum", json!({})).await;
    assert!(idle.unwrap_err().contains("no receiver is started"));

    bench.start().await;
    let measured = bench
        .call(
            "measure_spectrum",
            json!({ "seconds": 1.0, "at_hz": [7_050_000.0, 7_260_000.0], "trace_points": 64 }),
        )
        .await;
    assert!(measured["frames"].as_u64().unwrap() >= 5, "{measured}");
    let floor = measured["noise_floor_dbfs"].as_f64().unwrap();
    assert!((-170.0..-140.0).contains(&floor), "noise floor {floor}");

    // The simulator's carrier at 7.050 MHz, -60 dBFS. The spectrum is
    // scaled for noise, which shows a tone a little under its level.
    let carrier = &measured["at"][0];
    let level = carrier["dbfs"].as_f64().unwrap();
    assert!((-64.0..=-59.0).contains(&level), "{carrier}");
    assert!(carrier["snr_db"].as_f64().unwrap() > 80.0);
    // And nothing but noise where the simulator has nothing.
    assert!(measured["at"][1]["snr_db"].as_f64().unwrap() < 20.0);

    // The strongest signal is the broadcast station at 7.200 MHz.
    let peaks = measured["peaks"].as_array().unwrap();
    assert!(peaks.len() >= 5, "{peaks:?}");
    let strongest = peaks[0]["freq_hz"].as_f64().unwrap();
    assert!((strongest - 7_200_000.0).abs() < 500.0, "{strongest}");
    // Its carrier, which is most but not all of its -30 dBFS.
    let level = peaks[0]["dbfs"].as_f64().unwrap();
    assert!((-40.0..=-30.0).contains(&level), "{level}");
    assert_eq!(measured["trace_hz_dbfs"].as_array().unwrap().len(), 64);

    // Zoomed in, the carrier is placed to within a few hertz.
    let zoomed = bench
        .call(
            "measure_spectrum",
            json!({ "seconds": 0.5, "f_lo": 7_049_000.0, "f_hi": 7_051_000.0, "peaks": 1 }),
        )
        .await;
    let found = zoomed["peaks"][0]["freq_hz"].as_f64().unwrap();
    assert!((found - 7_050_000.0).abs() < 5.0, "{found}");
}

#[tokio::test(flavor = "multi_thread")]
async fn audio_is_measured_and_a_filter_change_is_not_heard() {
    let bench = bench();
    bench.start().await;
    let added = bench
        .call(
            "channel",
            json!({ "action": "add", "freq_hz": 7_200_000.0, "demod": "am" }),
        )
        .await;
    let id = added["channel"]["id"].as_u64().unwrap();
    // Let the filters and the gain control settle.
    tokio::time::sleep(std::time::Duration::from_millis(600)).await;

    // Undisturbed, the station is its tone and little else.
    let clean = bench
        .call(
            "measure_audio",
            json!({ "channel": id, "seconds": 1.0, "tones_hz": [1000.0] }),
        )
        .await;
    assert!(
        clean["tones_over_rest_db"].as_f64().unwrap() > 30.0,
        "{clean}"
    );
    assert_eq!(clean["click_count"], 0, "{clean}");
    assert_eq!(clean["changes"], json!([]));

    let wav = bench.dir.path().join("station.wav");
    let measured = bench
        .call(
            "measure_audio",
            json!({
                "channel": id,
                "seconds": 2.0,
                "tones_hz": [1000.0, 400.0],
                "wav_path": wav,
                "changes": [
                    { "at_s": 0.6, "param": "bandwidth", "value": 5000 },
                    { "at_s": 1.0, "preset": "10 k" },
                    { "at_s": 1.4, "param": "shape", "value": "soft" },
                ],
            }),
        )
        .await;

    // The station's tone, brought to -10 dBFS by the gain control.
    let tone = measured["tones"][0]["dbfs"].as_f64().unwrap();
    assert!((-14.0..=-8.0).contains(&tone), "1 kHz at {tone} dB");
    assert!(measured["tones"][1]["dbfs"].as_f64().unwrap() < tone - 50.0);

    // Three changes of filter, and nothing to hear of them.
    assert_eq!(measured["changes"].as_array().unwrap().len(), 3);
    for change in measured["changes"].as_array().unwrap() {
        assert_eq!(change["refused"], Value::Null, "{change}");
    }
    assert_eq!(measured["click_count"], 0, "{measured}");
    assert_eq!(measured["packets"]["flagged_discontinuous"], 0);
    assert_eq!(measured["packets"]["gaps_in_time_stamps"], 0);
    let packets = measured["packets"]["received"].as_u64().unwrap();
    assert!((95..=101).contains(&packets), "{packets} packets");
    assert_eq!(
        measured["channel_after"]["passband_hz"],
        json!([-5000.0, 5000.0])
    );

    // The recording is there, with as many samples as were measured.
    let file = std::fs::read(&wav).unwrap();
    assert_eq!(file.len() as u64, 44 + packets * 1920);

    // A change of mode starts the audio afresh, and that is seen.
    let restarted = bench
        .call(
            "measure_audio",
            json!({ "channel": id, "seconds": 1.0, "changes": [{ "at_s": 0.4, "demod": "usb" }] }),
        )
        .await;
    assert!(
        restarted["packets"]["flagged_discontinuous"]
            .as_u64()
            .unwrap()
            >= 1,
        "{restarted}"
    );

    let missing = bench
        .toolbox
        .call("measure_audio", json!({ "channel": 77 }))
        .await
        .unwrap_err();
    assert!(missing.contains("no channel 77"), "{missing}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_engine_itself_is_measured() {
    let bench = bench();
    let ping = bench.call("ping", json!({ "count": 5 })).await;
    for kind in ["connection_ms", "controller_ms"] {
        let median = ping[kind]["median"].as_f64().unwrap();
        assert!(median > 0.0 && median < 500.0, "{kind} {median}");
    }

    let idle = bench.call("stats", json!({})).await;
    assert_eq!(idle["stream"], Value::Null);
    assert_eq!(idle["clients"][0]["name"], "hugin-mcp");

    bench.start().await;
    bench
        .call(
            "channel",
            json!({ "action": "add", "freq_hz": 7_030_000.0, "demod": "cw" }),
        )
        .await;
    let rates = bench.call("stats", json!({ "seconds": 1.0 })).await;
    let pace = rates["stream"]["delivered_over_sample_rate"]
        .as_f64()
        .unwrap();
    assert!((pace - 1.0).abs() < 0.1, "pace {pace}");
    let threads = rates["stream"]["threads"].as_array().unwrap();
    let names: Vec<&str> = threads
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["spectrum", "channel 1"]);
    // Nobody takes the spectrum or the channel's audio, so their threads
    // have next to nothing to do.
    for thread in threads {
        let load = thread["cpu_percent"].as_f64().unwrap();
        assert!((0.0..50.0).contains(&load), "{thread}");
    }

    // What changes while watching is reported.
    let watching = bench.call("watch", json!({ "seconds": 1.0 }));
    let changing = async {
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        bench
            .call("device", json!({ "action": "center", "hz": 7_150_000.0 }))
            .await
    };
    let (watched, _) = tokio::join!(watching, changing);
    let shown = watched["shown"].as_array().unwrap();
    assert!(
        shown
            .iter()
            .any(|event| event["change"]["device"]["center_hz"] == 7_150_000.0),
        "{watched}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_benchmark_runs_flat_out_and_puts_things_back() {
    let bench = bench();
    bench
        .call(
            "device",
            json!({ "action": "open", "device": "sim,rate=192000,center=7150000" }),
        )
        .await;
    bench.call("device", json!({ "action": "start" })).await;

    let result = bench
        .call(
            "benchmark",
            json!({
                "signal_seconds": 20.0,
                "channels": [
                    { "freq_hz": 7_200_000.0, "demod": "am" },
                    { "freq_hz": 7_180_000.0, "demod": "usb" },
                ],
            }),
        )
        .await;
    // Faster than real time, with nothing lost.
    assert!(result["speed"].as_f64().unwrap() > 1.5, "{result}");
    assert!(result["signal_s"].as_f64().unwrap() > 5.0, "{result}");
    assert_eq!(result["lost_samples"], 0);
    assert_eq!(result["sample_rate"], 768_000.0);
    assert_eq!(result["channels"], 2);
    let threads = result["threads"].as_array().unwrap();
    assert_eq!(threads.len(), 3, "{result}");
    for thread in threads {
        assert!(
            thread["cpu_percent_in_real_time"].as_f64().unwrap() > 0.0,
            "{thread}"
        );
    }

    // The receiver is as it was, streaming, and the channels are gone.
    let state = bench.call("state", json!({})).await;
    assert_eq!(state["device"]["sample_rate"], 192_000.0);
    assert_eq!(state["device"]["center_hz"], 7_150_000.0);
    assert_eq!(state["device"]["stream"], "streaming");
    assert_eq!(state["channels"], json!([]));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_benchmark_cut_short_by_the_server_closing_puts_things_back() {
    let bench = std::sync::Arc::new(bench());
    bench
        .call(
            "device",
            json!({ "action": "open", "device": "sim,rate=192000,center=7150000" }),
        )
        .await;
    bench.call("device", json!({ "action": "start" })).await;

    // Far longer than the test waits for.
    let running = tokio::spawn({
        let bench = std::sync::Arc::clone(&bench);
        async move {
            let args = json!({ "signal_seconds": 600.0, "sample_rate": 2_400_000.0 });
            bench.toolbox.call("benchmark", args).await
        }
    });
    tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
    bench.toolbox.close();
    let outcome = tokio::time::timeout(std::time::Duration::from_secs(10), running)
        .await
        .expect("the benchmark went on after the server closed")
        .unwrap();
    assert!(outcome.unwrap_err().contains("closing"));

    let state = bench.call("state", json!({})).await;
    assert_eq!(state["device"]["sample_rate"], 192_000.0);
    assert_eq!(state["device"]["center_hz"], 7_150_000.0);
    assert_eq!(state["device"]["stream"], "streaming");
    assert_eq!(state["channels"], json!([]));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_link_to_an_engine_is_measured_where_there_is_one() {
    // On this machine there is no link to speak of, and that is said.
    let bench = bench();
    let local = bench.call("link", json!({})).await;
    assert_eq!(local["engine"], "bench");
    assert_eq!(local["transport"], "unix");
    assert_eq!(local["link"], Value::Null);
    assert_eq!(local["connections"], 1);

    // Over QUIC it has a round-trip time and counts its packets.
    let engine = Engine::start(vec![Box::new(SimDriver)], hugin_plugins::registry());
    let identity = hugin_net::Identity::generate();
    let listener =
        hugin_net::QuicListener::bind("127.0.0.1:0".parse().unwrap(), &identity).unwrap();
    let endpoint = Endpoint::Quic(listener.local_addr().to_string());
    tokio::spawn(hugin_engine::serve_quic(
        listener,
        engine.handle(),
        std::sync::Arc::new(hugin_net::Admission::Anyone),
    ));
    let nowhere = Endpoint::Unix(bench.dir.path().join("no-such.sock"));
    let mut registry = Registry::with_local(vec![("far".into(), endpoint)], nowhere);
    // A key and a memory of the test's own, not the user's.
    registry.set_net(hugin_client::NetConfig {
        identity: Some(bench.dir.path().join("identity.key")),
        known_engines: Some(bench.dir.path().join("known_engines")),
        accept_new: true,
    });
    let toolbox = Toolbox::new(Context::new(std::sync::Arc::new(registry)));
    toolbox.call("ping", json!({ "count": 20 })).await.unwrap();
    let far = toolbox.call("link", json!({})).await.unwrap();
    assert_eq!(far["transport"], "quic");
    assert_eq!(
        far["engine_key"],
        identity.public_key().fingerprint().to_string()
    );
    assert!(far["link"]["rtt_ms"].as_f64().unwrap() < 100.0, "{far}");
    assert!(far["link"]["sent_packets"].as_u64().unwrap() >= 20, "{far}");
    assert_eq!(far["link"]["lost_packets"], 0);
}
