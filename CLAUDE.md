# Hugin

SDR signal-monitoring program: a headless engine daemon (`hugind`) that does all
DSP, and a GTK4 client (`hugin-gtk`) that shows spectrum/waterfall, plays audio
and shows decoder output. They always talk over a socket: a Unix socket on
one machine, QUIC between machines. The protocol is written down in
`docs/protocol.md`; keep it true.

## Build

The dev shell (`flake.nix`, loaded by direnv) provides the toolchain and the
system libraries (gtk4, libairspyhf, alsa, opus). The GTK client does not
build outside it.

    cargo test --workspace
    cargo clippy --workspace --all-targets        # kept free of warnings
    cargo run -p hugind -- --device sim       # engine with the simulated receiver
    cargo run -p hugind -- --device airspyhf  # engine with an Airspy HF+
    cargo run -p hugind -- --device airspy,lo=125000000   # an Airspy R2 behind an up-converter
    cargo run -p hugin-gtk                    # spectrum, waterfall, click to tune, audio
    cargo run -p hugin-ctl -- hello           # state snapshot; see --help for more
    cargo run -p hugin-ctl -- engines         # engines that announce themselves; `-c NAME` reaches one
    cargo run -p hugin-ctl -- key show        # this user's key, as the line an engine's authorised keys want
    cargo run -p hugin-ctl -- stats --seconds 1   # load of each DSP thread, drops
    cargo run -p hugin-ctl -- param               # the receiver's settings; `param gain 12`, `rate 2500000`

Hardware tests are ignored by default:
`cargo test -p hugin-dev-airspyhf -- --ignored` (`-p hugin-dev-airspy` for
the R2) needs the receiver on USB, one that no
other program (including a running `hugind`) has open.

Outside direnv: `nix develop -c cargo test --workspace`.

`scripts/profile.sh [SECONDS]` profiles a release engine under a typical load
(simulator, four channels with listeners, a spectrum viewer) with perf and
writes what each thread spends its time on to `target/profile/report.txt`.
The lints every crate takes are in `[workspace.lints]`.

To check the GUI without putting a window on the desktop,
`scripts/gui-screenshot.sh out.png [hugin-gtk args]` runs engine, simulator
and client in a headless sway and saves a screenshot, without sound.
`scripts/gui-actions-test.sh [DIR]` drives the client through its actions over
D-Bus in the same kind of headless session and checks the results from the
engine's side; with a directory it also saves screenshots, one of them with
the context menu up. Neither pointer nor keyboard input can be injected
there, so what needs a real click or key press is checked by hand.
`hugin-ctl listen N --volume 0 --seconds 4` exercises the sound-card path
silently; `hugin-ctl audio N --wav FILE` records a channel for analysis.

## Measuring with the MCP server

`.mcp.json` registers `hugin` (started by `scripts/hugin-mcp.sh`). Prefer its
tools over ad-hoc scripts when checking a change against a running engine:

- `engines`, `state` — what is running where.
- `device`, `channel`, `spectrum_config` — control.
- `measure_audio` — records a channel and reports levels, tones, clicks and
  packet gaps; `changes` makes timed setting changes during the recording,
  which is how "does this click?" is answered in one call.
- `measure_spectrum` — noise floor, peaks, level at given frequencies.
- `stats`, `ping`, `benchmark` — the engine's own load, drops and latency.

An engine on another machine: `hugind --listen quic:0.0.0.0:7373 --announce`
there (with this user's key, from `hugin-ctl key show`, in its authorised
keys), and it appears in `engines` by its announced name. The server does
not trust an engine it has not met: `hugin-ctl -c NAME --accept-new hello`
once, after comparing the fingerprint. `link` says how the network
between is doing: round-trip time, packets lost, times reconnected. `RUST_LOG=hugin_engine=debug` turns on the
engine's debug log.

## Client actions, keys and scripting

Whatever `hugin-gtk` can do is a `GAction` on the application, listed in
`actions/act.rs` (`Act`, `ACTIONS`) and carried out in one place,
`Window::perform`. Controls, the context menu on the display
(`context_menu.rs`), key bindings and scripts all go through it. A new
function is added by a variant of `Act`, a line in `ACTIONS` and in
`Act::parse`, and an arm in `perform`; it is then bindable and scriptable
without more.

- `hugin-gtk --list-actions` prints every action, what it takes and the keys
  bound to it.
- Keys: defaults in `keys.rs`; the user's own in `~/.config/hugin/keys.toml`
  (never written by the program), in two tables: `[display]` for keys that
  act while the display has the keyboard (plain keys and arrows, which
  elsewhere are for typing), `[anywhere]` for the whole window.
  `"<Shift>Right" = "app.tune-step(10)"`; `"u" = ""` unbinds.
- Scripts: the program is single-instance per name (`se.hugin.Gtk`, or
  `se.hugin.Gtk.NAME` with `--instance NAME`), and its actions are on the
  session bus:

      gapplication action se.hugin.Gtk tune 7100000.0
      gapplication action se.hugin.Gtk mode "'cw'"
      gapplication action se.hugin.Gtk tune-step "int32 -1000"
      gapplication action se.hugin.Gtk channel-param-step "('high_cut', 2)"
      gdbus call --session --dest se.hugin.Gtk --object-path /se/hugin/Gtk \
          --method org.gtk.Actions.Describe mode     # state of an action

  Parameters are GVariant text: decimals for frequencies, quotes inside
  quotes for strings, `int32 ` before a negative whole number.

## Drawing the display

Everything in `SpectrumView` is drawn by the GPU, and nothing is drawn on
the CPU per frame. Keep it so.

- What changes with every spectrum row is OpenGL, in `spectrum_view/
  renderer.rs` and `renderer/`: a `History` (the rows, as a ring of texture
  rows) and one type per pass, each with its shader: `Waterfall`, `Trace`,
  `Markers` (drawn in two parts: the passbands under the trace, the
  lines over it). A pass finds its shader's settings once, when it is linked
  (`Uniform` fields, `Common`): no names are looked up while drawing. Per
  row the CPU uploads that row and works out the trace's decay; per frame
  it sets a few uniforms.
- What lies over it is GTK render nodes (colour rectangles and glyphs from
  GTK's atlas, no Cairo), one widget per layer, each with a model that is
  compared before anything is recorded again (`spectrum_view/paint.rs` has
  what they share): `ScaleOverlay` (grid and scales; the units stand once, in
  the corner), `TimeOverlay` (how long ago, down the waterfall),
  `BandOverlay` (band strip and station names, laid out by the pure
  `annotations.rs`), `ChannelOverlay` (the tuned frequency on a flag at
  the channel's line, and the edge being dragged with the filter's width)
  and `PointerOverlay` (the line, read-out and station box at the
  pointer). Moving the pointer re-records only the last; the level it
  reads is read anew four times a second, not with every row.
- Lines drawn by the shaders are as wide as the layers' at any scale
  factor (`Frame::scale`).
- A new element is a new pass or a new layer of its own, not an addition
  to an existing one. Something that changes per row belongs in a pass;
  something that changes when the user does something, in a layer.

Measured on the simulator: 143 GL frames in eight seconds, during which
the scale layer was recorded three times and the band layer twice.

## Look

- Every colour has a name in `theme.rs` (`Rgb` constants: `TRACE`,
  `SELECTED`, `ACCENT`, `GOOD`, `CAUTION`, `WARNING`, the band plan's
  kinds), and so have the distances (`GAP`, `GAP_WIDE`, `MARGIN`,
  `CONTROL_WIDTH`). Shaders get colours as uniforms set when they are
  linked, layers as `gdk::RGBA`, and `style.rs` as `@hugin_*` names
  defined at the top of the style sheet. No colour literal elsewhere.
- A row of the panel is `param_group::row` / `row_with_unit`: the name,
  the unit small after it, and a control `CONTROL_WIDTH` wide, so the
  controls stand in a column. What a value or a group is, small above
  it, is `style::legend` (written as a word; the style capitalises).
- The panel's width and which sections are open are `PanelSettings`,
  saved with the rest; the panel and the display share a `gtk::Paned`.
- The status line (`Status::message`, `cautions`) has a severity: a
  fault is red with an icon, what is merely not as wanted stands at the
  right in amber. A fetch is told of at the right too (`DataNote`,
  `Status::activity`): that it is under way, then for a few seconds
  that it went well, or in amber why it did not. When the display has nothing to show (connecting, no
  receiver, a fault), `Notice` says so over it (`Status::notice`).
- The waterfall's colours are a `Palette` (`palette.rs`, stops written
  here; `DisplaySettings.palette`, action `palette`). Peak hold is a
  second curve in the `Trace` pass (`peak-hold`, `peak-clear`); it
  starts afresh when the view changes, as its bins are then others.
- The windows beside the main one are actions too: `shortcuts` (made
  from the bindings in use, `shortcuts.rs`) and `about`; asked for
  again they close. The program's menu is `main_menu.rs`. The icon and
  the desktop file are in `crates/hugin-gtk/data/` (the PNG is the SVG
  through `rsvg-convert -w 256 -h 256`).

## Tuning, the receiver and the view

The program tunes in one way, whatever asked for it (a click, a key, a
list, a script): `Window::tune_to`. The rule, from `retune.rs`:

- A frequency within four tenths of the sample rate of the receiver's
  centre (`REACH`) is tuned without touching the receiver.
- For one further off the receiver is centred on the frequency, as far
  as it can be set there.
- The view is left alone if the frequency is in it, and centred on it
  (zoom kept) if not: `SpectrumView::show_tuned`. When the receiver was
  moved for the frequency, the view stays on the frequency and does not
  follow the receiver.

A receiver behind a frequency converter is opened with `lo=HZ` among its
arguments, whatever the driver (`airspy,lo=125000000`). The controller
takes `lo` out and wraps what the driver opened in `Converted`
(`hugin-device`): from there on every frequency in the engine, the
protocol and the clients is the antenna's, and nothing else knows of the
converter. `center=` beside `lo=` is the antenna's too. The setting
`converter_lo` corrects the oscillator while it runs, keeping the antenna
frequency. Only a converter that adds its oscillator is handled, not one
that mirrors the band.

Moving the receiver by itself (`center`, `center-here`) still takes the
view along by as much as the receiver moved.

## Band plan

Bands, their segments and labelled frequencies are data, never code. The
`Plan` is made of layers, later ones winning:

0. The EiBi broadcast schedules of the season, if they have been fetched
   to `~/.cache/hugin/eibi/` (see "Fetched data" below).
1. The files in `crates/hugin-bandplan/data/*.toml`, built in with
   `include_str!` (`BUILTIN`). A file with `region = N` is only used for
   that ITU region (`[annotations] region` in `gtk.toml`, `--region` in
   `hugin-ctl bandplan`). They are written by hand from public facts: do
   not copy other programs' band plan files into them (GPL/AGPL).
2. The user's `~/.config/hugin/bandplan.d/*.toml`, never written by the
   program: a file named like a built-in one replaces it, any other adds.
3. `~/.config/hugin/bookmarks.toml`, written by the client's
   `bookmark-add` / `bookmark-remove` (read again before every change).

The client shows the plan as a strip of bands along the bottom of the plot
and names at known frequencies (click to tune, in the station's mode), in
the "Band plan" section of the panel, and in the status line. Actions:
`bands`, `labels`, `band-step`, `station-step`, `bookmark-add`,
`bookmark-remove`, `plan-reload`. The engine and the protocol know nothing
of it.

A `Station` may have a `schedule = { time = "0600-0800", days = "Mo-Fr" }`
(UTC; `Schedule`, `UtcTime`). Only what is on the air is shown, listed and
stepped to (`Plan::on_air`, `next_station`, `station_near` take the time);
the client looks at the clock every ten seconds. The NCDXF beacon
frequencies show the beacon whose turn it is (`ncdxf::on_air`, worked out
from the clock alone). Time is always passed in, never read inside the
crate's queries, so everything is testable at a fixed moment.

## Location and conditions

Where the receiver's antenna is, is engine state (`EngineState.location`,
`Command::SetLocation`, `StateChange::Location`): `hugind --location
57.71,11.97` or a Maidenhead locator, `hugin-ctl location [PLACE|none]`.
The GTK client may override it (`location = { lat_deg, lon_deg }` in
`gtk.toml`).

`hugin-prop` turns place, time and space weather into what is shown:
`Sun` (elevation, day/twilight/night, next rise or set), `SpaceWeather`
(solar flux, Kp, NOAA's R/S/G scales), `Estimate` (a highest and lowest
usable frequency and a `Rating` per band) and `Report`, which puts them
together for `hugin-ctl conditions` and the client's "Conditions" section.
The estimate is rule-of-thumb arithmetic, not a propagation model, and
says so wherever it is shown; do not present it as a measurement.

The "Conditions" section is laid out as instruments are (`side_panel/
conditions_section.rs` and the directory of that name): every value has a
place it keeps, what it is stands small above it, and colour is kept for
what it means — green for a band that is open, amber for caution, red for
a warning, dim for what is closed or unknown; a quiet day shows no colour
but the bands. `ConditionsModel` works out what is shown, without widgets
and with tests; `TileView`, `RangeBar` and `BandTable` are widgets of
their own that each show their part. The classes are in `style.rs`, the
program's one style sheet. A band in a table is a button: a click goes to
the band (the action `band-at`: its middle is tuned, by the usual rule,
and the whole band shown).

The program must work without the network. A fetch runs in a thread of
its own, a failure is said where the data would have been shown (with the
reason, and that the rest works), and is tried again after ten minutes.
Old space weather says how old it is, and is dropped after two days.

## Fetched data

`hugin-data` is the only crate that uses the network, and the engine does
not depend on it. It fetches two things:

- the EiBi schedule file of the season (`EibiCache`: conditional GET, kept
  in `~/.cache/hugin/eibi/`, asked for again after a week). EiBi's author
  gives the lists free to use, copy and distribute; the server only offers
  plain HTTP;
- the space weather from NOAA's SWPC (`SwpcCache`: three small JSON files,
  public domain, over HTTPS, kept in `~/.cache/hugin/swpc/`, asked for
  again after half an hour).


- `hugin-ctl data update [--force]`, `hugin-ctl data status`.
- `hugin-gtk` fetches in the background when what is at hand is missing or
  old (`fetch = false` in `gtk.toml` turns that off; `--offline` does for
  one run; the action `data-update` fetches now).
- The GUI test scripts run with `--offline` and a cache directory of their
  own, so they neither fetch nor show what was fetched.
  For `scripts/gui-screenshot.sh`: `HUGIN_CACHE=DIR` shows from a cache,
  `LOCATION=57.71,11.97` gives the engine a place, `SCREEN=1280x1500` a
  taller screen (the whole panel), `ONLINE=1` lets it fetch. (Not `SIZE`:
  the dev shell sets that.)
- A fetch must say nothing of the user: a generic User-Agent only.

## Crates (`crates/`)

- `hugin-types` — ids, `StreamTime`, parameter descriptions, plugin events. serde only.
- `hugin-proto` — wire protocol: preamble, framing codec, control messages.
- `hugin-net` — how the protocol is carried: lanes over a stream or over
  QUIC (quinn, rustls), keys and fingerprints, the list of known engines.
  Feature `testing` has a lossy UDP relay.
- `hugin-buf` — `SharedBufferPool` (pooled, refcounted buffers) and `Doublemap` (a double-mapped ring, used by the spectrum's `Windower`).
- `hugin-dsp` — filters, mixer, half-band decimator, resampler, `Ddc`, FFT `Analyzer`.
  Block stages implement `Stage` (slice in, append to `Vec` out). Filter design
  is in `design/`: Kaiser windows, and equiripple (Remez) for the half-bands.
- `hugin-testsig` — tones and their measurement, for the tests of the DSP crates.
- `hugin-device` — `Driver` / `Receiver` / `IqSink` traits for receiver backends,
  and what the backends share: `OpenArgs` (`serial`, `rate`, `center`), `nearest_in`.
- `hugin-dev-sim` — simulated receiver with a scene of test signals.
- `hugin-dev-airspyhf` — Airspy HF+ through libairspyhf (hand-written FFI, pkg-config).
- `hugin-dev-airspy` — Airspy R2 and Mini through libairspy, likewise. The
  library hands over complex floats; `Gain` (one setting, or stage by
  stage) is worked out apart from the device, with tests.
- `hugin-plugin-api` — `Demodulator` trait and the plugin `Registry`.
- `hugin-demod` — AM, USB, LSB and CW demodulators. They share one
  `ChannelFilter` (edges, a `shape` setting sharp/normal/soft, the level
  after it); each has its filter presets.
- `hugin-plugins` — `registry()`: the plugins compiled into this build.
- `hugin-engine` — engine library: controller thread, IQ frame fan-out, spectrum
  thread, one worker thread per channel, socket server.
- `hugind` — daemon binary.
- `hugin-client` — client connection library, no GTK. Feature `playback` adds
  the jitter-buffered sound-card output (cpal) and Opus decoding; `Player`
  is the whole way from an audio packet to the sound card. `Reconnect`
  keeps a client with its engine; feature `discovery` finds engines by the
  names they announce (`EngineRef`, `Discovery`).
- `hugin-gtk` — GTK4 client: OpenGL spectrum and waterfall in a `GtkGLArea`,
  one channel with audio, its mode and filter set in the panel's
  "Channel" section and nowhere else; the top bar is for what is read
  (tuned frequency, receiver centre, level) and the volume. Everything it can
  do is an action (see below). Widgets are GObject
  subclasses (`SpectrumView`, `TopBar`, `SidePanel` and its sections,
  `StatusBar`) that report what the user does as action enums through a
  callback and know nothing of the engine; `Session` holds the engine state
  and sends commands, without widgets; `Window` connects the two
  (`window/`: `perform`, `fetch`, `trust`). The thread that talks to the
  engine is `net/` (`Worker`).
  `DisplaySettings` (scales, split, decay) is saved in
  `~/.config/hugin/gtk.toml`. How the display is drawn is under
  "Drawing the display" below.
- `hugin-ctl` — CLI client for debugging, scripting and tests: one file
  per subcommand, `Engine` for the connection they share.
  `hugin-ctl bandplan at HZ | list | export DIR | check FILE |
  import-sdrpp FILE` looks things up in the band plan without an engine;
  `hugin-ctl data update | status` fetches the broadcast schedules and
  the space weather; `hugin-ctl location` and `hugin-ctl conditions` show
  and set the receiver's place and what follows from it.
- `hugin-data` — fetches and caches data from elsewhere (EiBi schedules
  and NOAA space weather) with `ureq`. Blocking; callers use a thread.
- `hugin-prop` — conditions at the receiver from place, time and space
  weather: `Sun`, `SpaceWeather`, `Estimate`, `Report`. Pure arithmetic.
- `hugin-bandplan` — what is known about frequencies: `Band`s with
  `Segment`s and `Station`s (labelled frequencies), read from TOML
  `PlanFile`s into a `Plan` that answers "what is at / in / next to".
  No GTK, no engine. See "Band plan" below.

- `hugin-mcp` — MCP server (stdio) for measuring, benchmarking and debugging
  engines: any number of them, by name, on Unix sockets or QUIC, or found by
  mDNS. `Link` is one connection as an actor with a state mirror; `Registry`
  the engines known; `tools/` one file per tool; `measure/` pure measurement
  functions. The protocol layer (`rpc.rs`) is hand-written JSON-RPC.

More crates are added per milestone (further hardware backends, decoders).

## The network path

`hugin-net` carries the protocol; `hugin-proto` knows no sockets.

- What an engine sends goes in three lanes that do not wait for each
  other (`Lanes`): control, spectrum, audio. Over a Unix socket they share
  the stream; over QUIC control and spectrum are streams and audio is
  datagrams. The engine's loop for a client (`connection.rs`) waits for no
  socket: it fills the lanes with `try_send`. A full control lane ends the
  connection (closed and told why, `Link::close`); full media lanes drop
  and count. No more questions are read from a client than the
  controller's answers have room for (`DIRECT_QUEUE`), so none is lost. Keep it so: nothing on the
  path to a client may be unbounded or awaited by the controller.
- Every engine and client has an Ed25519 key (`Identity`), made on first
  use. The client remembers each engine's (`KnownEngines`, as ssh does)
  and refuses a changed one: by address for an engine given by address,
  by name for one found by name (mDNS can be answered by anyone). TLS checks keys, never names or dates.
- An engine lets in the keys in its list (`AuthorizedKeys`, read anew
  for every client; `Admission`), asked at the door in `serve_quic`;
  another key is answered `Reject` with the line to add. What a key may
  do (`Access`) goes with the client into the controller, the one place
  a `listen` client's commands are refused. The Unix socket has full
  control. `--allow-anyone` is for tests and one's own network.
- A client does not trust an engine it has not met
  (`NetConfig::accept_new`): the connection ends before `Hello` with
  `ClientError::UnknownEngine`, whose `trust()` remembers the key. In
  `hugin-gtk` the question is answered by the action `engine-trust`,
  which names the fingerprint it trusts.
- Both ends keep the link alive (2 s) and give up after 8 s of silence;
  an engine that shuts down says so (`QuicCloser`). A client that means to
  stay uses `Reconnect` (with `Backoff`), which stops only where trying
  cannot help (`ClientError::is_final`). Subscriptions end with their
  connection; `hugin-gtk` asks for its streams anew on every `Connected`.
- An engine may be asked for by name (`EngineRef::Named`): looked up by
  mDNS at every attempt (`hugin-client`, feature `discovery`).
- Audio is placed by the stream time each packet carries
  (`AudioTimeline`): lost packets are concealed by the decoder, late ones
  are not played. The cushion before the sound card follows the measured
  jitter (`JitterMeter`), 120 to 400 ms. What audio is (48 kHz, 20 ms
  packets) is written once, in `hugin_proto::audio_format`.
- Tests: the engine's integration tests run over both transports
  (`tests/support/test_engine.rs`, `both`); `tests/impaired.rs` puts a
  lossy relay between (`hugin_net::testing::Relay`, seeded). Their clients
  have a key and a `known_engines` of their own, never the user's: a test
  must not touch `~/.config/hugin` or `~/.local/state/hugin`.
  `scripts/gui-reconnect-test.sh [DIR]` kills and restarts an engine
  under the client in a headless session, and sends it to another.

## Architecture rules

- All DSP runs in the engine. The client never receives wideband IQ.
- Fixed topology: device thread → pooled refcounted `IqFrame`s → spectrum,
  recorder and channel threads. No flowgraph scheduler.
- The device thread never blocks: an empty pool or a full queue means drop,
  count and mark a discontinuity.
- The spectrum is one long FFT (default 262144 points) over a ring of the
  latest samples, taken every `sample_rate / rows_per_s` samples, counted in
  samples and never by the clock. Rows are linear power in pooled buffers;
  each client's `Viewport` reduces them to its columns with max/avg/min and
  only then converts to dB. Trace decay is done in the client.
- A channel is a mixer + decimator (`Ddc`) to the rate its demodulator asks
  for (12 or 24 kS/s), the demodulator, AGC, and an interpolator to 48 kHz
  audio in 20 ms packets. Audio is encoded per client (PCM or Opus).
- The level of the signal a channel listens to is measured by its
  demodulator after the channel filter (`Demodulator::level`, mean power,
  1 for a full-scale carrier) and rides in the header of every audio
  frame (`MediaHeader::level`, 0.75 dB steps). The client shows it as
  dBFS (`LevelMeter`), never as S-units: nothing is calibrated.
  `hugin-ctl listen` prints it.
- Nothing is made that nobody takes. Use is read from the broadcast
  senders (`receiver_count`), with no bookkeeping: the spectrum thread
  does no FFT while no connection holds the rows (a connection holds them
  only while it has a spectrum subscription, `Subscriptions`), and a
  channel thread lets frames go while nobody takes its audio, starting
  afresh when somebody does. A started receiver that goes unused
  (`Controller::in_use`) for `EngineConfig::standby_after` (`hugind
  --standby SECONDS|never`, 30 s) is put in standby by the watchdog and
  started again by the next subscription (`Controller::wake`);
  `OpenDevice::wanted` is the wish, `StreamStatus` what clients see. Being
  connected is not use. Whatever later takes the stream by itself (a
  recorder) must count in `in_use`.
- Statistics are relaxed atomic counters, written by the thread they are
  about and read by the controller when a client asks (`ClientMsg::Stats`).
  Nothing waits on them, and the device thread's path gains nothing.
- The controller thread is the sole owner of `EngineState`. Commands are
  absolute sets; every change is broadcast to all clients with a revision.
- A change of a demodulator setting never resets the channel: the controller
  forwards the accepted value and the running demodulator's `set_param`
  keeps its history, crossfading filters (`ComplexFir::set_taps`). A channel
  filter's length depends on its shape only, never on its width, so the
  delay stays put. Only a change of mode or a gap in the stream starts the
  chain afresh, with a fade-in.
- The display scales are fixed: nothing follows the signal by itself. They
  are fitted once on first use and when the user asks.
- Control messages are `postcard`; changing any message type means bumping
  `hugin_proto::PROTO_VERSION`.
- The engine must stay buildable for aarch64: no x86-only code without a
  fallback, no GUI dependencies.

## Conventions

- Edition 2024. Shared dependency versions live in `[workspace.dependencies]`.
- Types, enums and their impls go in their own file, named after the type.
- Submodules use `foo.rs` + `foo/`, not `mod.rs`.
- Complex IQ samples are `num_complex::Complex32`.
- POSIX syscalls go through the `nix` crate, not raw `libc`.
- DSP crates are synchronous; tokio is used only for sockets.
- Every milestone step must be testable without hardware (simulator or file
  backend).
