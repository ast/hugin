# Hugin

SDR signal-monitoring program: a headless engine daemon (`hugind`) that does all
DSP, and a GTK4 client (`hugin-gtk`) that shows spectrum/waterfall, plays audio
and shows decoder output. They always talk over a socket (Unix or TCP).

## Build

The dev shell (`flake.nix`, loaded by direnv) provides the toolchain and the
system libraries (gtk4, libairspyhf, alsa, opus). The GTK client does not
build outside it.

    cargo test --workspace
    cargo run -p hugind -- --device sim       # engine with the simulated receiver
    cargo run -p hugind -- --device airspyhf  # engine with an Airspy HF+
    cargo run -p hugin-gtk                    # spectrum, waterfall, click to tune, audio
    cargo run -p hugin-ctl -- hello           # state snapshot; see --help for more

Hardware tests are ignored by default:
`cargo test -p hugin-dev-airspyhf -- --ignored` needs an Airspy HF+ that no
other program (including a running `hugind`) has open.

Outside direnv: `nix develop -c cargo test --workspace`.

To check the GUI without putting a window on the desktop,
`scripts/gui-screenshot.sh out.png [hugin-gtk args]` runs engine, simulator
and client in a headless sway and saves a screenshot, without sound.
`hugin-ctl listen N --volume 0 --seconds 4` exercises the sound-card path
silently; `hugin-ctl audio N --wav FILE` records a channel for analysis.

## Crates (`crates/`)

- `hugin-types` — ids, `StreamTime`, parameter descriptions, plugin events. serde only.
- `hugin-proto` — wire protocol: preamble, framing codec, control messages.
- `hugin-buf` — `SharedBufferPool` (pooled, refcounted buffers) and `Doublemap` (unused so far).
- `hugin-dsp` — filters, mixer, half-band decimator, resampler, `Ddc`, FFT `Analyzer`.
  Block stages implement `Stage` (slice in, append to `Vec` out).
- `hugin-testsig` — test signal generators.
- `hugin-device` — `Driver` / `Receiver` / `IqSink` traits for receiver backends.
- `hugin-dev-sim` — simulated receiver with a scene of test signals.
- `hugin-dev-airspyhf` — Airspy HF+ through libairspyhf (hand-written FFI, pkg-config).
- `hugin-plugin-api` — `Demodulator` trait and the plugin `Registry`.
- `hugin-demod` — AM, USB, LSB and CW demodulators.
- `hugin-plugins` — `registry()`: the plugins compiled into this build.
- `hugin-engine` — engine library: controller thread, IQ frame fan-out, spectrum
  thread, one worker thread per channel, socket server.
- `hugind` — daemon binary.
- `hugin-client` — client connection library, no GTK. Feature `playback` adds
  the jitter-buffered sound-card output (cpal) and Opus decoding.
- `hugin-gtk` — GTK4 client: OpenGL spectrum and waterfall in a `GtkGLArea`,
  one channel with mode selector and audio.
- `hugin-ctl` — CLI client for debugging, scripting and tests.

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
- The controller thread is the sole owner of `EngineState`. Commands are
  absolute sets; every change is broadcast to all clients with a revision.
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
