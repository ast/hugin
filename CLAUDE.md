# Hugin

SDR signal-monitoring program: a headless engine daemon (`hugind`) that does all
DSP, and a GTK4 client (`hugin-gtk`) that shows spectrum/waterfall, plays audio
and shows decoder output. They always talk over a socket (Unix or TCP).

## Build

The dev shell (`flake.nix`, loaded by direnv) provides the toolchain and the
system libraries (gtk4, libairspyhf, alsa, opus). The GTK client does not
build outside it.

    cargo test --workspace
    cargo clippy --workspace --all-targets        # kept free of warnings
    cargo run -p hugind -- --device sim       # engine with the simulated receiver
    cargo run -p hugind -- --device airspyhf  # engine with an Airspy HF+
    cargo run -p hugin-gtk                    # spectrum, waterfall, click to tune, audio
    cargo run -p hugin-ctl -- hello           # state snapshot; see --help for more
    cargo run -p hugin-ctl -- stats --seconds 1   # load of each DSP thread, drops

Hardware tests are ignored by default:
`cargo test -p hugin-dev-airspyhf -- --ignored` needs an Airspy HF+ that no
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

An engine on another machine: `hugind --listen tcp:0.0.0.0:7373 --announce`
there (TCP is unauthenticated: only on a trusted network), and it appears in
`engines` by its announced name. `RUST_LOG=hugin_engine=debug` turns on the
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
  `Markers`. A pass finds its shader's settings once, when it is linked
  (`Uniform` fields, `Common`): no names are looked up while drawing. Per
  row the CPU uploads that row and works out the trace's decay; per frame
  it sets a few uniforms.
- What lies over it is GTK render nodes (colour rectangles and glyphs from
  GTK's atlas, no Cairo), one widget per layer, each with a model that is
  compared before anything is recorded again (`spectrum_view/paint.rs` has
  what they share): `ScaleOverlay` (grid and scales), `BandOverlay` (band
  strip and station names, laid out by the pure `annotations.rs`),
  `SignalOverlay` (marks at the signals found, once a second) and
  `PointerOverlay` (the line, read-out and station box at the pointer).
  Moving the pointer re-records only the last.
- A new element is a new pass or a new layer of its own, not an addition
  to an existing one. Something that changes per row belongs in a pass;
  something that changes when the user does something, in a layer.

Measured on the simulator: 143 GL frames in eight seconds, during which
the scale layer was recorded three times and the band layer twice.

## Tuning, the receiver and the view

The program tunes in one way, whatever asked for it (a click, a key, a
list, a script): `Window::tune_to`. The rule, from `retune.rs`:

- A frequency within four tenths of the sample rate of the receiver's
  centre (`REACH`) is tuned without touching the receiver.
- For one further off the receiver is moved so that the frequency lies a
  quarter of the sample rate from the new centre (`PLACE`): clear of the
  centre, with its DC spike, and of the edges. It lies on the side it was
  approached from, so that going on the same way there is most of a band
  ahead. The centre is a whole number of kilohertz, within what the
  receiver can be set to.
- The view is left alone if the frequency is in it, and centred on it
  (zoom kept) if not: `SpectrumView::show_tuned`. When the receiver was
  moved for the frequency, the view stays on the frequency and does not
  follow the receiver.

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

## Identifying a signal

`hugin-sigid` has a `Catalog` of `KnownSignal`s, the kinds of signal the
Signal Identification Guide (sigidwiki.com) lists, and matches a signal
against it by where it is and how wide (`Catalog::identify` gives
`Candidate`s with a score for ranking and the reason in words). A
frequency the kind is listed at counts for more than lying somewhere in a
wide range; a width far from the listed ones rules a kind out.

The wiki states no licence for its contents. So:

- Nothing of the catalogue comes with the program, and never may.
- Only facts are taken (name, frequencies, widths, mode, modulation,
  location, the page's address): no descriptions, pictures or recordings.
  A candidate links to its page for those.
- It is fetched only when the user asks: `hugin-ctl data signals`, or the
  first `identify` in the client. Never in the background, and not by
  `data update`. `SigidCache` asks in pages of 500 with ten seconds
  between, as the wiki's robots.txt asks; the whole catalogue is two
  requests, kept in `~/.cache/hugin/sigidwiki/` for a month.

`hugin-ctl identify HZ [--width HZ]` lists candidates. In the client, the
action `identify` (key `i`, the "Identify" section, the context menu)
takes the signal the engine found within the channel's passband
(`identify::Subject::of_channel`), or just the tuned frequency if none
was found, and lists what it may be; a row opens the wiki page.

## Finding signals

The engine finds signals; the client says what is known of them.

- `hugin_dsp::spectrum::Detector` sums full-resolution rows of power,
  takes the noise floor from the quietest fifth of the cells in each
  stretch of about 50 kHz, and reports the runs of cells that stand out of
  it (`Detection`: edges, strongest frequency to the bin, level, SNR in
  one bin's bandwidth). It says that something is there, not what.
- A client asks with `StreamSpec::Signals { threshold_db, every_ms }` and
  gets a `ServerMsg::Signals` per interval (`SignalsSub`, fed from the
  connection's rows like a spectrum subscription). Each report stands
  alone; tracking over time is the client's.
- `hugin-ctl signals` prints them with what the band plan names there.
- In `hugin-gtk`, `found::classify` marks each as known (a station of the
  plan on the air there), seen before, or new, from the plan and the
  `SeenLog` (`~/.local/share/hugin/seen.toml`, written by the client, in
  500 Hz cells). `SignalOverlay` marks them under the plot, brightest when
  new; the "Signals" section lists those in view. Actions: `signals`,
  `signal-step`, `unknown-step`.
- The GUI test scripts use a data directory of their own, so the log of a
  test run is not the user's.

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
- `hugin-buf` — `SharedBufferPool` (pooled, refcounted buffers) and `Doublemap` (a double-mapped ring, used by the spectrum's `Windower`).
- `hugin-dsp` — filters, mixer, half-band decimator, resampler, `Ddc`, FFT `Analyzer`.
  Block stages implement `Stage` (slice in, append to `Vec` out). Filter design
  is in `design/`: Kaiser windows, and equiripple (Remez) for the half-bands.
- `hugin-testsig` — test signal generators.
- `hugin-device` — `Driver` / `Receiver` / `IqSink` traits for receiver backends.
- `hugin-dev-sim` — simulated receiver with a scene of test signals.
- `hugin-dev-airspyhf` — Airspy HF+ through libairspyhf (hand-written FFI, pkg-config).
- `hugin-plugin-api` — `Demodulator` trait and the plugin `Registry`.
- `hugin-demod` — AM, USB, LSB and CW demodulators, each with its channel filter,
  a `shape` setting (sharp/normal/soft) and filter presets.
- `hugin-plugins` — `registry()`: the plugins compiled into this build.
- `hugin-engine` — engine library: controller thread, IQ frame fan-out, spectrum
  thread, one worker thread per channel, socket server.
- `hugind` — daemon binary.
- `hugin-client` — client connection library, no GTK. Feature `playback` adds
  the jitter-buffered sound-card output (cpal) and Opus decoding.
- `hugin-gtk` — GTK4 client: OpenGL spectrum and waterfall in a `GtkGLArea`,
  one channel with mode and filter selectors and audio. Everything it can
  do is an action (see below). Widgets are GObject
  subclasses (`SpectrumView`, `TopBar`, `SidePanel` and its sections,
  `StatusBar`) that report what the user does as action enums through a
  callback and know nothing of the engine; `Session` holds the engine state
  and sends commands, without widgets; `Window` connects the two.
  `DisplaySettings` (scales, split, decay) is saved in
  `~/.config/hugin/gtk.toml`. How the display is drawn is under
  "Drawing the display" below.
- `hugin-ctl` — CLI client for debugging, scripting and tests.
  `hugin-ctl bandplan at HZ | list | export DIR | check FILE |
  import-sdrpp FILE` looks things up in the band plan without an engine;
  `hugin-ctl data update | status` fetches the broadcast schedules and
  the space weather; `hugin-ctl location` and `hugin-ctl conditions` show
  and set the receiver's place and what follows from it; `hugin-ctl
  signals` lists the signals the engine finds.
- `hugin-data` — fetches and caches data from elsewhere (EiBi schedules,
  NOAA space weather, and on request the sigidwiki catalogue) with
  `ureq`. Blocking; callers use a thread.
- `hugin-sigid` — a catalogue of known kinds of signal and the matching
  of a found signal against it. Pure; serde for the cached catalogue.
- `hugin-prop` — conditions at the receiver from place, time and space
  weather: `Sun`, `SpaceWeather`, `Estimate`, `Report`. Pure arithmetic.
- `hugin-bandplan` — what is known about frequencies: `Band`s with
  `Segment`s and `Station`s (labelled frequencies), read from TOML
  `PlanFile`s into a `Plan` that answers "what is at / in / next to".
  No GTK, no engine. See "Band plan" below.

- `hugin-mcp` — MCP server (stdio) for measuring, benchmarking and debugging
  engines: any number of them, by name, on Unix sockets or TCP, or found by
  mDNS. `Link` is one connection as an actor with a state mirror; `Registry`
  the engines known; `tools/` one file per tool; `measure/` pure measurement
  functions. The protocol layer (`rpc.rs`) is hand-written JSON-RPC.

More crates are added per milestone (further hardware backends, decoders).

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
