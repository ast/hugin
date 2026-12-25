# Hugin: Airspy R2 on shack, aarch64, and a network path to trust

## Context

The Airspy R2 (behind a Ham-It-Up, LO 125 MHz) is on `shack`, a Raspberry
Pi 4 (aarch64, 4 cores, 4 GB, 4K pages). It should work in hugin two ways:
plugged into fractal with a local engine, or left on shack with `hugind`
streaming to clients over Ethernet/Tailscale.

Found today:

- No Airspy R2 backend (only HF+), and no notion of a converter offset.
- hugin's `flake.nix` is an x86_64 dev shell only: no package, overlay or
  module. Shack has no udev rules, service or open port for radio.
- aarch64 should compile as is (one AVX2 path with a portable fallback);
  speed on the Pi is unmeasured. Each channel mixes at the full input rate.
- The network path is plain TCP: no liveness, no reconnection, no
  authentication or encryption, audio/spectrum/control on one stream,
  exact-version match, no test over TCP, no discovery in the GTK client.

Decided with Albin: **QUIC** between machines (Unix socket stays for a
local engine), **SSH-style key pairs** for access, **all four parts, staged**.

Non-goals: a propagation of wideband IQ to clients (all DSP stays in the
engine); a web client; NAT traversal/relays (Tailscale does that);
supporting old protocol versions (a mismatch is refused clearly, not bridged).

## Milestone 1 — Airspy R2 backend and converter offset (no protocol change)

New crate `crates/hugin-dev-airspy`, copied in shape from
`crates/hugin-dev-airspyhf` (`build.rs` pkg-config `libairspy`, private
`ffi.rs` written by hand from `airspy.h`, `airspy_driver.rs`,
`airspy_receiver.rs`):

- `airspy_set_sample_type(FLOAT32_IQ)` so the callback hands
  `&[Complex32]` to `IqSink::push` with `dropped_samples`, as the HF+ does.
- Args: `serial`, `rate` (default 2.5 MS/s until the Pi is measured),
  `center`. Rates read from the device. Range 24–1800 MHz.
- Params (group `gain`, live): `gain_mode` (linearity / sensitivity /
  manual), `gain` (0–21), `lna`, `mixer`, `vga`, `lna_agc`, `mixer_agc`;
  `bias_tee` (advanced, off by default: it puts DC on the antenna socket);
  `packing` (advanced).
- Same `catch_unwind` → `DeviceGone`, stop/close order, refused unknown
  args before touching hardware, one `#[ignore]` hardware test.
- Feature `airspy` in `crates/hugind/Cargo.toml` (default), a line in
  `hugind::drivers()` (`crates/hugind/src/main.rs:49`).

Converter, for any driver: `hugin-device/src/converted.rs`, a `Converted`
wrapper implementing `Receiver` around a `Box<dyn Receiver>`.

- `--device airspy,lo=125000000`: the controller takes `lo` out of the
  `DeviceArgs` before `driver.open` and wraps the result
  (`crates/hugin-engine/src/controller.rs:578`).
- `center()`, `set_center()`, `freq_ranges` are shifted by the LO (clamped
  at 0), so every client, the band plan and `retune.rs` see antenna
  frequencies and need no change.
- A live param `converter_lo` (Hz, group `converter`) corrects the
  crystal's error; it rides in the generic `DeviceState.params`.
- Sum-mixing (up-converter) only; an inverting converter is not supported
  and `lo` says so in its description.

Around it:

- Simulator accepts 2.5, 6 and 10 MS/s (`hugin-dev-sim/src/sim_receiver.rs:10`)
  so high rates can be tested and profiled without hardware.
- `hugin-ctl rate HZ` and `hugin-ctl param ID VALUE` (missing today).
- GTK rate label in MS/s from 1 MS/s up (`receiver_section.rs:165`).
- Dev shell gains `pkgs.airspy`.

Verify: `cargo test --workspace`, clippy clean; a `Converted` unit test
with a fake receiver; sim at 10 MS/s through `measure_spectrum`. With the
R2 moved to fractal: `hugind --device airspy,lo=125000000`, tune a known
broadcast station, set `converter_lo` until `measure_spectrum` puts its
carrier on frequency. (Fractal needs `hardware.airspy.enable` for USB
access; I will check, not change, the fractal config.)

## Milestone 2 — aarch64 package, shack service, measurement

hugin `flake.nix`:

- `forAllSystems` over x86_64-linux and aarch64-linux.
- `packages.<sys>.hugind` (engine + `hugin-ctl`, `buildRustPackage` with
  `cargoLock`, no GTK), `packages.<sys>.hugin-gtk`, and
  `packages.x86_64-linux.hugind-aarch64` built with
  `pkgsCross.aarch64-multiplatform` (minutes, not the hours of binfmt).
- `overlays.default`, `nixosModules.default`: `services.hugind` with
  `enable`, `package`, `device`, `listen`, `announce`, `name`, `location`,
  `authorizedKeys` (M4), `openFirewall`, `interfaces`. System user
  `hugind` in `plugdev`, `StateDirectory=hugind`, `Restart=on-failure`,
  `ProtectSystem=strict`, `ProtectHome`, `NoNewPrivileges`, device access
  limited to USB.
- `checks`: the workspace tests and clippy.

`nixos-shack` (plain modules in its own style, header comments saying why):

- `flake.nix`: input `hugin` with `inputs.nixpkgs.follows`.
- `modules/sdr.nix`: `hardware.airspy.enable` (udev, `plugdev`), `airspy`
  tools, albin in `plugdev`.
- `modules/hugind.nix`: imports the hugin module, enables the service
  with `airspy,lo=125000000`, the cross-built package, port open on
  `end0` and `tailscale0` only.
- README: the radio section moves out of "Not done yet".
- Deploys to the Pi are run only when Albin says so, each time; the
  watchdog is not touched.

Fast loop before the service exists: `nix build .#hugind-aarch64`,
`nix copy --to ssh://shack`, run by hand over ssh.

Measure on the Pi (MCP `engines`, `stats`, `benchmark`, `measure_audio`,
`measure_spectrum`, over today's TCP on the LAN): load per thread and drops
at 2.5 and 10 MS/s with 1 and 4 channels and a viewer. The default rate
follows the numbers. If 10 MS/s does not fit, a shared first decimation
stage is a separate piece of work, proposed with the numbers, not assumed.

Verify: `nix flake check`; `nix build .#hugind-aarch64` runs on shack;
ignored hardware test passes there; `hugin-gtk --connect tcp:shack:7373`
plays a station from fractal; zero device drops over ten minutes.

## Milestone 3 — the network path (PROTO_VERSION 11)

New crate `hugin-net` (tokio, `quinn`, `rustls`), used by engine and
clients; `hugin-proto` stays free of sockets.

- `Endpoint` gains `quic:HOST:PORT`; plain `tcp:` is removed, so no
  unauthenticated listener remains. Unix is unchanged.
- A connection is three lanes behind one trait:
  - **control** — reliable, ordered: a bidirectional stream;
  - **spectrum** — a stream of its own, bounded, rows dropped when the
    client is slow (`Gap`, counted, as now);
  - **audio** — QUIC datagrams (a 20 ms Opus packet fits; PCM16 over QUIC
    falls back to a stream). Over Unix all three share the one socket.
- Engine `connection.rs` becomes a reader plus one writer task per lane
  with bounded queues: a blocked write no longer stops reads, pongs or
  state. `direct_rx` becomes bounded.
- Liveness from QUIC: keep-alive 2 s, idle timeout 8 s, both ends. Connect
  has a timeout. RTT, loss and congestion window come from quinn's stats.
- Version: ALPN `hugin/11`; `Hello` carries the version range, the engine
  answers `Reject { reason }` naming both versions. mDNS TXT `proto` is
  checked by discovery. Unused `ReceiverReport` and `ServerMsg::Time` go.
- Identity (QUIC requires TLS): every engine and client makes an Ed25519
  key on first run (`~/.local/state/hugin/identity.key`, 0600; the service
  in `/var/lib/hugind`), presented as a self-signed certificate and
  checked by custom rustls verifiers against pinned public keys. In this
  milestone the client pins the engine on first use and the engine admits
  any key, logging its fingerprint; milestone 4 closes that.
- Audio under loss: playout placed by `MediaHeader.t` (a missing packet is
  20 ms of concealment, a late one is dropped); Opus in-band FEC with
  expected loss set from the link, PLC in `AudioDecoder`; the cushion
  follows measured jitter between 60 and 400 ms.
- `hugin-client`: `Session` that reconnects (backoff 0.5 s → 10 s with
  jitter), takes the fresh `Welcome` and resubscribes. GTK, ctl and MCP
  all use it. GTK's `Notice` says "Reconnecting to shack…" and carries on.
- Discovery moves from `hugin-mcp/src/discovery.rs` into `hugin-client`
  (feature `discovery`): `--connect shack`, `hugin-ctl engines`, and a GTK
  action `engine` with the found and remembered engines in the main menu.
- MCP tool `link`: RTT, loss, datagrams dropped, reconnects.
- `docs/protocol.md`: the wire protocol written down as a specification.

Tests:

- Engine integration tests run over both Unix and QUIC on loopback.
- `hugin-net` test support: an in-process UDP relay with seeded loss,
  delay, reordering and blackhole. Cases: audio stays continuous at 5 %
  loss; control is intact at 20 %; a silent peer is noticed within the
  idle timeout at both ends; a 10 s blackhole ends in a resumed session;
  a reader that stops does not stall pings.
- On the real link: `tc netem` on shack (by hand, with sudo) and
  `measure_audio` over LAN and Tailscale.

## Milestone 4 — access

- Engine `--authorized-keys FILE`: one `ed25519 BASE64 NAME [listen]` per
  line, read again when it changes. An unknown key completes TLS and is
  answered `Reject` with its fingerprint, so it can be added; then closed.
- `listen` keys may subscribe but not send `Command`s (checked in the
  controller, the one place commands pass).
- Client `~/.config/hugin/known_engines`: first contact asks (GTK dialog
  with the fingerprint; `hugin-ctl --accept-new`); a changed key is
  refused with an explanation, never silently accepted.
- `hugin-ctl key show`; mDNS TXT `fp=` as a hint, never as trust.
- `services.hugind.authorizedKeys` in the shack flake (public keys, so no
  agenix); the engine's key stays in `/var/lib/hugind`.
- The Unix socket stays as it is (directory 0700).

Verify: unit tests for the files and verifiers; integration tests for
unknown key, `listen` key sending a command, changed engine key; from a
second machine without a listed key the connection is refused by name.

## Process

1. On approval the design is committed as
   `docs/superpowers/specs/2026-12-25-remote-engine-design.md`.
2. Each milestone gets its detailed step plan (writing-plans) when it
   starts, is built test-first on a branch, and ends with
   `cargo test --workspace`, clippy, the measurements above and updates to
   `CLAUDE.md` and `README.md` in both repos.
3. Milestones 3 and 4 bump `PROTO_VERSION`; fractal and shack are updated
   together.
