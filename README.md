# Hugin

An SDR signal-monitoring program in two parts: a headless engine, `hugind`,
that owns the receiver and does all the signal processing, and a GTK4
client, `hugin-gtk`, that shows spectrum and waterfall, plays audio and lets
you tune. They always talk over a socket, so the client can run on the same
machine or on another one.

![hugin-gtk showing the simulated 40 m band](docs/screenshot.png)

## What it does

- **Receivers:** Airspy HF+ (through libairspyhf), Airspy R2 and Mini
  (through libairspy; `lo=HZ` puts any receiver behind an up-converter, so
  that all frequencies are the antenna's), and a simulated receiver
  with a band of test signals, so that everything can be tried and tested
  without hardware.
- **Spectrum and waterfall** drawn on the GPU, from one long FFT (262144
  points by default) in the engine. Zoom and pan with the pointer; fixed,
  adjustable level scales; drag the line between plot and waterfall, or the
  level labels, to change them.
- **Channels:** AM, USB, LSB and CW demodulators with 80 dB channel filters,
  a choice of filter shape, filter presets, and passband edges that can be
  dragged on the spectrum. Changing a filter while listening does not click.
- **Audio** to the sound card, uncompressed locally or as Opus over a
  network.
- **Everything is an action:** a context menu on the display (right-click),
  key bindings you can change, and scripting over D-Bus all use the same
  list of functions.
- **Measuring:** an MCP server and a command-line client to inspect, control
  and measure running engines, found by name or by mDNS.

## Building

The dev shell in `flake.nix` (loaded by direnv, or `nix develop`) provides
the toolchain and the system libraries: GTK 4, libairspy, libairspyhf, ALSA and Opus.

    cargo test --workspace
    cargo run -p hugind -- --device sim         # engine with the simulated receiver
    cargo run -p hugind -- --device airspyhf    # engine with an Airspy HF+
    cargo run -p hugind -- --device airspy,lo=125000000   # an Airspy R2 behind a 125 MHz up-converter
    cargo run -p hugin-gtk                      # the client

Engine and client must be built from the same version: the protocol between
them carries a version number and both sides insist on the same one.

## Using the client

- Click on the spectrum or waterfall to tune there; drag to pan; scroll to
  zoom. Shift+scroll and Ctrl+scroll tune in fine and coarse steps.
- Right-click for a menu at that frequency: tune here, centre the receiver
  here, mode, filter, view and display.
- With the display focused (click it, or press Escape): Left/Right tune,
  Up/Down choose a wider or narrower filter, `u` `l` `a` `c` choose the
  mode, `+` `-` `0` zoom, `f` fits the level scales to the signal, F9 shows
  or hides the settings panel.

`hugin-gtk --list-actions` prints every action with the keys bound to it.
Your own bindings go in `~/.config/hugin/keys.toml`:

```toml
# While the display has the keyboard.
[display]
"w" = "app.channel-param-step(('high_cut', 1))"
"s" = "app.channel-param-step(('high_cut', -1))"

# Anywhere in the window.
[anywhere]
"F5" = "app.fit-levels"
```

A running client can be driven from a script, over the session bus:

    gapplication action se.hugin.Gtk tune 7100000.0
    gapplication action se.hugin.Gtk mode "'cw'"
    gapplication action se.hugin.Gtk tune-step "int32 -1000"

## An engine on another machine

    hugind --device airspyhf --listen quic:0.0.0.0:7373 --announce
    hugin-ctl engines                  # those that announce themselves
    hugin-gtk --connect NAME           # or --connect quic:HOST:7373

Between machines engine and client talk QUIC: encrypted, and each end
with a key of its own, made on first use. A client remembers the key of
every engine it meets (`~/.config/hugin/known_engines`) and refuses one
that shows another key later, as ssh does. A client that loses its engine
says so and connects again by itself when the engine is back; sound
survives the odd lost packet.

An engine lets in only the clients whose keys it has been given, in
`~/.config/hugin/authorized_keys` (or `--authorized-keys FILE`), one to a
line. A client shows its line with

    hugin-ctl key show                 # ed25519 BASE64 you@machine

and one that is refused is told the line to add. With ` listen` after
the name a client may listen and look, but not change anything. The file
is read anew for every client that comes; no restart is needed.

The first time a client meets an engine it shows the fingerprint of the
engine's key and asks: `hugin-gtk` in a dialog, `hugin-ctl` by refusing
until told `--accept-new`. Compare it with what the engine says of itself
(in its log when it starts, or `hugin-ctl key show --file` on its key
file). `--announce` makes the engine findable by name (mDNS).

The protocol is written down in `docs/protocol.md`.

## Command line and measuring

`hugin-ctl` talks to an engine from a terminal:

    cargo run -p hugin-ctl -- hello               # state snapshot
    cargo run -p hugin-ctl -- stats --seconds 1   # load of each DSP thread, drops
    cargo run -p hugin-ctl -- audio 1 --wav out.wav

`hugin-mcp` is an MCP server for the same purpose, for use from an MCP
client such as Claude Code (`.mcp.json` registers it). Its tools list the
engines there are, show and change their state, and measure: spectrum
peaks and noise floor, audio levels, tones and clicks, the engine's load,
latency and throughput.

## Layout

The workspace is a set of small crates under `crates/`: the wire protocol,
DSP, receiver backends, demodulators, the engine library and daemon, the
client library, and the GTK, command-line and MCP clients. `CLAUDE.md`
describes each of them and the rules the architecture follows.
