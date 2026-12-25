# The Network Path Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Engine and clients on different machines talk over QUIC, with an identity at each end, lanes that cannot hold each other up, liveness, reconnection, discovery by name, and audio that survives lost packets.

**Architecture:** A new crate `hugin-net` owns sockets, TLS and the mapping of the protocol's three lanes (control, spectrum, audio) onto a transport: one multiplexed stream for a Unix socket, separate QUIC streams and datagrams between machines. The engine's per-client loop only fills bounded queues and never waits for a socket. `hugin-client` keeps its `Client` API (so GTK, ctl and MCP change little) and gains a reconnecting session and discovery.

**Tech Stack:** `quinn` 0.11, `rustls` 0.23 with aws-lc-rs (already in the tree through ureq), `rcgen` 0.14, tokio, `mdns-sd`.

**Spec:** `docs/superpowers/specs/2026-12-25-remote-engine-design.md` (Milestone 3)

## Global Constraints

- `PROTO_VERSION` becomes 11, once, in Task 3. Plain `tcp:` endpoints are removed: no unauthenticated network listener remains.
- `hugin-proto` stays free of sockets. `hugin-net` has no GTK and no engine dependency. The engine must build for aarch64.
- QUIC: ALPN `hugin`, keep-alive 2 s, idle timeout 8 s, both ends. Connect timeout 5 s.
- Default port 7373 (now UDP).
- Keys: Ed25519. Client `~/.local/state/hugin/identity.key` (0600); engine `$STATE_DIRECTORY/identity.key` when set (the service), else the same user path. Pinned engines: `~/.config/hugin/known_engines`.
- In this milestone the engine admits any client key and logs its fingerprint; the client pins an engine on first use and refuses a changed key. Asking the user and authorised keys are milestone 4.
- Bounded queues only on the network path. A full control queue ends the connection (the client reconnects); full media queues drop and count.
- Types in their own files; no `mod.rs`; clippy clean; tests need no hardware and no multicast.
- Commit messages end with `Co-Authored-By: Claude Fable 5.2 <noreply@anthropic.com>`.

## Review Focus

- A peer that goes silent without closing (cable pulled): both ends notice within the idle timeout and say so; the client resumes when the engine is back.
- An engine reached under a new address or name with the same key, and an engine with a changed key at a known address: the first connects, the second is refused with both fingerprints.
- A client that reads nothing: the engine's memory for it stays bounded and its pings to other clients are unaffected.
- An audio packet larger than a datagram may be (PCM): still delivered, in order.
- `--connect NAME` where two engines announce the same name, or none does: an error that lists what was found.

---

### Task 1: Identity, fingerprints and pinned engines (`hugin-net`, no sockets)

**Files:** Create `crates/hugin-net/{Cargo.toml,src/lib.rs,src/identity.rs,src/public_key.rs,src/fingerprint.rs,src/known_engines.rs,src/known.rs,src/net_error.rs}`; modify root `Cargo.toml` (workspace deps `hugin-net`, `quinn`, `rustls`, `rcgen`, `rustls-pki-types`, `base64`, `sha2`).

**Interfaces — produces:**
- `PublicKey([u8; 32])`: `to_text() -> String` (`ed25519 BASE64`), `FromStr`, `fingerprint() -> Fingerprint`, `from_certificate(der: &[u8]) -> Result<PublicKey, NetError>` (the Ed25519 key of a certificate's SubjectPublicKeyInfo).
- `Fingerprint`: `Display` as `SHA256:` + unpadded base64 of SHA-256 of the 32 key bytes.
- `Identity`: `generate() -> Identity`, `load_or_create(path: &Path) -> Result<Identity, NetError>` (PKCS#8 PEM, file 0600, directory created 0700), `public_key() -> PublicKey`, `certificate() -> CertificateDer<'static>` (self-signed, subject `hugin`), `private_key() -> PrivateKeyDer<'static>`, `default_path() -> PathBuf`.
- `KnownEngines`: `load(path) -> Result<KnownEngines, NetError>` (missing file is empty), `check(&self, host: &str, key: &PublicKey) -> Known`, `pin(&mut self, host: &str, key: &PublicKey) -> Result<(), NetError>` (appends a line `HOST ed25519 BASE64`), `default_path()`.
- `Known`: `Same`, `New`, `Changed { pinned: PublicKey }`.

- [ ] Tests first: a generated identity's certificate gives back its public key; `load_or_create` twice gives the same key and the file is 0600; a fingerprint is stable text for fixed key bytes; `PublicKey` text round-trips and refuses junk; `KnownEngines`: new, then pinned is `Same` after reload, another key is `Changed` with the pinned one, comment and blank lines are kept, a malformed line is an error naming its line number.
- [ ] Run, see them fail; implement; `cargo test -p hugin-net`; clippy; commit "Identities and pinned engines".

### Task 2: Lanes over a stream and over QUIC (`hugin-net`)

**Files:** Create `src/{tls.rs,quic_config.rs,quic_listener.rs,server_conn.rs,client_conn.rs,lanes.rs,trust.rs,link_stats.rs,peer.rs}`, `tests/lanes.rs`; modify `crates/hugin-proto/src/frame.rs`.

**Interfaces — produces:**
- `hugin_proto::Frame::to_datagram(&self) -> Bytes`, `Frame::from_datagram(Bytes) -> Result<Frame, ProtoError>` (the frame body without the length prefix).
- `Lanes { control: mpsc::Sender<Frame>, spectrum: mpsc::Sender<Frame>, audio: mpsc::Sender<Frame> }` with capacities `CONTROL_QUEUE = 256`, `SPECTRUM_QUEUE = 4`, `AUDIO_QUEUE = 10`. Dropping `Lanes` closes the connection once the control queue is flushed.
- `ServerConn`: `from_stream<S: AsyncRead + AsyncWrite + Unpin + Send + 'static>(S) -> ServerConn`; `start(self) -> (FrameReader, Lanes)`; `stats(&self) -> Option<LinkStats>`. `FrameReader::next(&mut self) -> Option<Result<Frame, NetError>>` yields the client's control frames.
- `QuicListener::bind(addr: SocketAddr, identity: &Identity) -> Result<QuicListener, NetError>`; `local_addr()`; `accept(&self) -> Option<(ServerConn, Peer)>`; `Peer { addr: SocketAddr, key: PublicKey }`.
- `Trust`: `Pinned(PublicKey)`, `Any`.
- `ClientConn`: `from_stream(S)`; `connect_quic(addr: &str, identity: &Identity, trust: Trust) -> Result<(ClientConn, PublicKey), NetError>` (5 s); `send(&mut self, &Frame)`; `recv(&mut self) -> Option<Result<Frame, NetError>>` (control, spectrum and audio merged); `stats()`.
- `LinkStats { rtt: Duration, lost_packets: u64, sent_packets: u64, congestion_window: u64 }`.
- `NetError::KeyMismatch { expected: Fingerprint, found: Fingerprint }`, `Timeout`, `Closed(String)`, …

Mapping: over a stream, one writer task takes from the three queues in the order control, audio, spectrum, and frames are length-prefixed as today. Over QUIC: the client opens a bidirectional stream (control); the engine opens two unidirectional streams, spectrum and audio-that-does-not-fit, each starting with one byte (1, 2) saying which; an audio frame goes as a datagram when `to_datagram().len() <= connection.max_datagram_size()`, else on the audio stream. One writer task per lane. TLS: both ends present their self-signed certificate; the verifiers check the handshake signature and the key (`Trust`), not names or dates.

- [ ] Tests first (`tests/lanes.rs`, each run for a `tokio::io::duplex` stream and for QUIC on `127.0.0.1:0`): control frames arrive both ways in order; a spectrum frame and audio frames arrive with their headers; a 4 kB audio frame arrives over QUIC; with nobody reading, `spectrum.try_send` reports full after its capacity and control still passes on QUIC; `Trust::Pinned` with another key fails with `KeyMismatch`; the listener's `Peer.key` is the client's; closing either end ends the other's `recv`/`next` with `None`.
- [ ] Fail, implement, pass, clippy, commit "Lanes over a stream and over QUIC".

### Task 3: The engine on lanes, and `quic:` endpoints (PROTO_VERSION 11)

**Files:** Modify `crates/hugin-proto/src/{lib.rs,endpoint.rs,client_msg.rs,server_msg.rs,welcome.rs}` (delete `receiver_report.rs`, `time_anchor.rs`), `crates/hugin-engine/src/{connection.rs,server.rs,audio_sub.rs,conn_error.rs,lib.rs}`, `crates/hugind/src/{main.rs,announcement.rs}`; tests `crates/hugin-engine/tests/*.rs`.

**Interfaces:**
- Consumes Task 2's `ServerConn`, `Lanes`, `QuicListener`, `Peer`; Task 1's `Identity`.
- Produces: `Endpoint::{Unix(PathBuf), Quic(String)}` (`quic:HOST:PORT`; `tcp:` is refused with "plain TCP is gone: use quic:"); `hugin_proto::DEFAULT_PORT = 7373`; `run_connection(conn: ServerConn, engine: EngineHandle) -> Result<(), ConnError>`; `serve_quic(listener: QuicListener, engine: EngineHandle)`; `ConnError::ControlBacklog`; `ClientMsg::Report`, `ServerMsg::Time`, `Welcome.time` removed.
- The connection loop awaits no socket: control goes to `lanes.control` with `try_send` (full → `ControlBacklog`), spectrum frames to `lanes.spectrum` with `try_send` (full → counted, `Gap` on the control lane), `AudioSub` sends to `lanes.audio`. The direct queue from the controller is bounded at 64.
- `hugind`: `--listen quic:0.0.0.0:7373`; the identity is loaded once and its fingerprint logged at start; each client's fingerprint is logged when it joins; `--announce` needs a `quic:` listener and adds TXT `fp=<fingerprint>`.

- [ ] Tests first: the existing engine tests take a `Transport` parameter and run over Unix and QUIC loopback (a shared `tests/common/mod.rs`… as `tests/common.rs` included with `#[path]`, since `mod.rs` is not used here); new `a_client_that_stops_reading_does_not_stall_the_engine` (stats.rs: after it, a second client's ping answers within 100 ms and the first is disconnected or has `Gap`s counted); endpoint parsing tests.
- [ ] Fail, implement, pass over both transports, clippy, commit "The engine on lanes, and QUIC between machines".

### Task 4: The client over QUIC, pinning, and a session that reconnects

**Files:** Modify `crates/hugin-client/src/{client.rs,client_error.rs,lib.rs}`; create `src/{net_config.rs,session.rs,session_event.rs,backoff.rs}`; modify `crates/hugin-gtk/src/{net.rs,window.rs,status…}`, `crates/hugin-ctl/src/main.rs`, `crates/hugin-mcp/src/link.rs`.

**Interfaces — produces:**
- `NetConfig { identity: Identity, known_engines_path: PathBuf }`, `NetConfig::for_user() -> Result<NetConfig, ClientError>`.
- `Client::connect(endpoint, name, &NetConfig)`: for `quic:` checks `KnownEngines` (`New` → pinned and reported in `Welcome`'s companion `Connected { pinned_now: bool, engine_key }`; `Changed` → `ClientError::EngineKeyChanged { host, pinned, found }`). `Client::stats() -> Option<LinkStats>`. `send`/`recv` as before.
- `Backoff`: 0.5 s doubling to 10 s, ±20 % jitter, `reset()`.
- `Session::spawn(endpoint, name, config) -> (mpsc::Sender<ClientMsg>, mpsc::Receiver<SessionEvent>)`; `SessionEvent::{Connected(Box<Welcome>), Event(ServerEvent), Lost { reason: String, retry_in: Duration }, Refused(String)}`. `Refused` (a changed key, a version mismatch) ends the session: retrying cannot help. Messages sent while disconnected are dropped; the user of the session subscribes again on every `Connected`.
- GTK: `net.rs` runs a `Session`; on `Lost` the `Notice` reads "Lost the engine (REASON). Trying again…" and the status line is a caution, not a fault; on `Connected` the window takes the snapshot and subscribes as at start. ctl stays one-shot. MCP `Link` uses `Client::connect` with `NetConfig`.

- [ ] Tests first: `Backoff` sequence; `Session` against an engine in the test that is stopped and started again on the same port → `Connected`, `Lost`, `Connected`; first contact pins and a second engine identity on that port gives `Refused`; version mismatch gives `Refused` naming both versions.
- [ ] Fail, implement, pass, `scripts/gui-actions-test.sh`, commit "A client that pins its engine and reconnects".

### Task 5: Impairment relay and the tests that need it

**Files:** Create `crates/hugin-net/src/testing.rs` (feature `testing`), `crates/hugin-net/src/testing/{relay.rs,impairment.rs}`; `crates/hugin-engine/tests/impaired.rs`.

**Interfaces:** `Relay::start(upstream: SocketAddr, impairment: Impairment) -> Relay`; `addr()`; `set(&self, Impairment)`; `Impairment { loss: f32, delay: Duration, jitter: Duration, blackhole: bool, seed: u64 }` (seeded, so runs repeat).

- [ ] Tests: at 5 % loss for 10 s, audio packets received ≥ 90 % and control answers all pings; at 20 % loss every command still gets its result; blackhole → client `Lost` and engine `leave` both within 10 s; blackhole 10 s then clear → the session is `Connected` again within 12 s.
- [ ] Commit "A lossy link to test against".

### Task 6: Audio that survives lost packets

**Files:** `crates/hugin-engine/src/audio_sub.rs`; `crates/hugin-client/src/{audio_decoder.rs,jitter_buffer.rs}`; create `crates/hugin-client/src/{audio_timeline.rs,jitter_meter.rs}`; `crates/hugin-gtk/src/net.rs`, `crates/hugin-ctl/src/main.rs`.

**Interfaces:** engine Opus encoder with in-band FEC on and expected loss 10 %. `AudioDecoder::conceal(&mut self, out: &mut Vec<f32>)` (20 ms of PLC; silence for PCM) and `decode_fec(&mut self, next: &[u8], out)`. `AudioTimeline::push(&mut self, t: StreamTime, discontinuity: bool, payload: &[u8], decoder: &mut AudioDecoder, out: &mut Vec<f32>)`: in order → decoded; one packet missing → FEC from this one, then this one; 2–5 missing → concealed, then this one; more, or flagged → decoder reset; older than expected → dropped. `JitterMeter` (arrival spread, RFC 3550 style) → `JitterBuffer::set_target(ms)` clamped 60–400.

- [ ] Tests first for `AudioTimeline` (each case above gives the right number of samples and never out-of-order audio), `JitterMeter`, `set_target`; in `impaired.rs`: at 5 % loss the recorded tone has no gap longer than 20 ms of silence.
- [ ] Commit "Audio that survives lost packets".

### Task 7: Finding engines by name

**Files:** move `crates/hugin-mcp/src/discovery.rs` → `crates/hugin-client/src/discovery.rs` (feature `discovery`), create `src/found_engine.rs`; `crates/hugin-gtk/src/{args.rs,actions/act.rs,window/perform.rs,main_menu.rs}`; `crates/hugin-ctl/src/main.rs`; `crates/hugin-mcp/src/{registry.rs,tools/link.rs}`.

**Interfaces:** `FoundEngine { name, endpoint: Endpoint, proto: Option<u16>, fingerprint: Option<String> }`; `discover(for: Duration) -> Vec<FoundEngine>`; `resolve(name: &str, within: Duration) -> Result<Endpoint, ClientError>` (none or several of that name → error listing what was found; a `proto` other than ours → error naming both). An `--connect` value without `:` or `/` is a name. `hugin-ctl engines`. GTK action `engine` (string: name or endpoint; reconnects the session there) with found and last-used engines in the main menu; the last endpoint is saved in `gtk.toml`. MCP tool `link` (RTT, lost and sent packets, congestion window, reconnects).

- [ ] Tests: name-or-endpoint parsing; `resolve` over a fake list (pure function `pick(found, name)`); MCP `link` against a QUIC loopback engine. The multicast round trip stays `#[ignore]`.
- [ ] Commit "Engines found by name".

### Task 8: The protocol written down, and the service

**Files:** `docs/protocol.md`; `CLAUDE.md`, `README.md`; `nix/module.nix` (UDP port, `quic:` listen, state directory for the key); in `~/src/nixos/nixos-shack` `modules/hugind.nix`.

- [ ] `docs/protocol.md`: transports and lanes, handshake, framing, every message, identities and pinning, timeouts, what is dropped when. Checked against the code by reading both.
- [ ] `nix flake check`; the shack system builds; hand Albin the deploy command. Then on the real link: `hugin-ctl ping`, MCP `link` and `measure_audio` over LAN and Tailscale, cable pulled for ten seconds with hugin-gtk running.
- [ ] Commit "The wire protocol as a document".
