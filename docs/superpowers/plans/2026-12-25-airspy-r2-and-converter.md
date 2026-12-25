# Airspy R2 Backend and Converter Offset Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `hugind --device airspy,lo=125000000` receives shortwave through an Airspy R2 behind a Ham-It-Up, with every client seeing antenna frequencies.

**Architecture:** A new backend crate in the shape of `hugin-dev-airspyhf`, with the gain arithmetic split out as a pure type so it is tested without hardware. The converter is a `Receiver` wrapper in `hugin-device` that the controller puts around whatever a driver opens when the device arguments carry `lo`; nothing in the protocol or the clients changes.

**Tech Stack:** Rust 2024, libairspy 1.0 through hand-written FFI and pkg-config, the existing `Driver`/`Receiver`/`IqSink` traits.

**Spec:** `docs/superpowers/specs/2026-12-25-remote-engine-design.md` (Milestone 1)

## Global Constraints

- No protocol change: `PROTO_VERSION` stays 10. Settings ride in the generic `DeviceState.params`.
- `cargo clippy --workspace --all-targets` stays free of warnings; `cargo test --workspace` passes without hardware.
- Types, enums and their impls go in their own file, named after the type. No `mod.rs`.
- No x86-only code. The engine must build for aarch64.
- FFI is written by hand from `airspy.h` (libairspy 1.0.10); no bindgen.
- Hardware tests are `#[ignore]`.
- Commit messages end with `Co-Authored-By: Claude Fable 5.2 <noreply@anthropic.com>`.

## Review Focus

- `lo` that is not a number, negative, or larger than the tuner's top frequency: refused with a message naming `lo`, before any hardware is touched.
- A frequency asked for below 0 Hz or above the shifted range: clamped by the inner receiver, and the frequency reported back is the antenna frequency actually tuned.
- `center=` given together with `lo=`: means the antenna frequency.
- `converter_lo` changed while streaming: the reported centre stays the antenna frequency the tuner is now really on, in `EngineState` as well as in the stream.
- A gain value out of range or between steps for the R2: snapped, and the snapped value is what is reported back.

---

### Task 1: `Converted`, a receiver behind a frequency converter

**Files:**
- Create: `crates/hugin-device/src/converted.rs`
- Modify: `crates/hugin-device/src/lib.rs` (module and `pub use converted::Converted`)
- Modify: `crates/hugin-engine/src/controller.rs` (`open_device`, about line 578)
- Test: unit tests in `converted.rs`; `crates/hugin-engine/tests/converter.rs`

**Interfaces:**
- Produces:
  - `Converted::LO_ARG: &str = "lo"`, `Converted::LO_PARAM: &str = "converter_lo"`
  - `Converted::split_args(args: &DeviceArgs) -> Result<(DeviceArgs, Option<f64>), DeviceError>` — the arguments without `lo`, with `center` (if present) raised by the LO, and the LO in Hz. `InvalidArg` when `lo` is not a finite number greater than 0.
  - `Converted::new(inner: Box<dyn Receiver>, lo_hz: f64) -> Converted`, which implements `Receiver`.

Behaviour, antenna = tuner − LO:
- `center()` is `inner.center() - lo`; `set_center(hz)` is `inner.set_center(hz + lo)? - lo`.
- `capabilities().freq_ranges`: each range lowered by the LO, its lower edge clamped to 0, ranges wholly below 0 left out.
- `params()`: the inner ones followed by `converter_lo` — `ParamKind::Float { min: 0.0, max: 2e9, step: 1.0, log: false }`, unit `Hz`, group `converter`, label `Converter LO`, `live: true`, default the LO it was opened with.
- `set_param("converter_lo", Float(v))`: stores the new LO and retunes the tuner so the antenna centre stays (`inner.set_center(antenna + v)`); returns `Float(v)`. Any other id goes to the inner receiver.
- Everything else delegates.

- [ ] **Step 1: Write the failing unit tests** in `converted.rs`, with a `Fake` receiver in the test module (ranges `[(24e6, 1800e6)]`, `set_center` clamps to the range and rounds to whole Hz, no params):

```rust
#[test] fn frequencies_are_the_antennas() {
    let mut rx = Converted::new(Box::new(Fake::at(132.1e6)), 125e6);
    assert_eq!(rx.center(), 7.1e6);
    assert_eq!(rx.set_center(14.2e6).unwrap(), 14.2e6);
    assert_eq!(rx.capabilities().freq_ranges, vec![(0.0, 1675e6)]);
}
#[test] fn a_frequency_out_of_range_reports_what_was_tuned() {
    let mut rx = Converted::new(Box::new(Fake::at(132.1e6)), 125e6);
    assert_eq!(rx.set_center(2000e6).unwrap(), 1675e6);
}
#[test] fn changing_the_lo_keeps_the_antenna_frequency() {
    let mut rx = Converted::new(Box::new(Fake::at(132.1e6)), 125e6);
    let set = rx.set_param("converter_lo", &ParamValue::Float(124_998_700.0)).unwrap();
    assert_eq!(set, ParamValue::Float(124_998_700.0));
    assert_eq!(rx.center(), 7.1e6);
    assert!(rx.params().iter().any(|(d, v)| d.id == "converter_lo"
        && *v == ParamValue::Float(124_998_700.0)));
}
#[test] fn arguments_are_split() {
    let args: DeviceArgs = "airspy,lo=125000000,center=7100000,serial=AB".parse().unwrap();
    let (inner, lo) = Converted::split_args(&args).unwrap();
    assert_eq!(lo, Some(125e6));
    assert_eq!(inner.get("lo"), None);
    assert_eq!(inner.get("center"), Some("132100000"));
    assert_eq!(inner.get("serial"), Some("AB"));
    assert_eq!(Converted::split_args(&"sim".parse().unwrap()).unwrap().1, None);
}
#[test] fn a_bad_lo_is_refused() {
    for bad in ["sim,lo=abc", "sim,lo=-5", "sim,lo=0", "sim,lo=inf"] {
        assert!(matches!(Converted::split_args(&bad.parse().unwrap()),
            Err(DeviceError::InvalidArg(msg)) if msg.contains("lo")));
    }
}
```

(Match `DeviceError::InvalidArg`'s real shape from `device_error.rs`.)

- [ ] **Step 2:** Run `cargo test -p hugin-device converted` — fails: `Converted` not found.
- [ ] **Step 3:** Implement `Converted` as above.
- [ ] **Step 4:** Run `cargo test -p hugin-device` — passes.
- [ ] **Step 5: Write the failing engine test** `crates/hugin-engine/tests/converter.rs`, set up as `tests/handshake.rs` is: open `sim,lo=125000000,center=7100000`, start, and assert from the broadcast state that `device.center_hz == 7.1e6`, that `device.params` has `converter_lo`, that `SetCenter(14.2e6)` gives `center_hz == 14.2e6`, and that `SetDeviceParam { id: "converter_lo", value: Float(124_998_700.0) }` leaves `center_hz == 14.2e6` with the param's new value in the state. Also: `OpenDevice("sim,lo=abc")` gives a `CmdResult` error containing `lo`.
- [ ] **Step 6:** Run `cargo test -p hugin-engine --test converter` — fails.
- [ ] **Step 7:** In `Controller::open_device`: call `Converted::split_args(args)` first (error → `Err(err.to_string())`, before the current device is closed), open the driver with the inner arguments, wrap the receiver when an LO came back. `enumerate` matching keeps using `serial`. If the test shows the stream's own centre going stale after a `converter_lo` change, make the `SetDeviceParam` path refresh it the way `SetCenter` does.
- [ ] **Step 8:** Run `cargo test -p hugin-engine` and `cargo clippy --workspace --all-targets` — pass, no warnings.
- [ ] **Step 9:** Commit: "A receiver behind a frequency converter".

### Task 2: `hugin-dev-airspy`, the Airspy R2 backend

**Files:**
- Create: `crates/hugin-dev-airspy/{Cargo.toml,build.rs}`, `src/{lib.rs,ffi.rs,gain.rs,gain_mode.rs,airspy_driver.rs,airspy_receiver.rs}`
- Modify: root `Cargo.toml` (`[workspace.dependencies]` entry), `crates/hugind/Cargo.toml` (feature `airspy`, in `default`), `crates/hugind/src/main.rs` (`drivers()`), `flake.nix` (`pkgs.airspy` in `buildInputs`)

**Interfaces:**
- Produces: `hugin_dev_airspy::AirspyDriver` (`Driver`, `name() == "airspy"`).
- Shape, error texts ("Airspy: could not {what} (error {code})"), `catch_unwind` → `SourceEvent::DeviceGone`, stop-then-close in `Drop`, and refusing unknown arguments before the hardware is touched: as `crates/hugin-dev-airspyhf/src/airspyhf_receiver.rs`.

Decisions:
- `Cargo.toml`: `links = "airspy"`; `build.rs` probes `libairspy` at least `1.0`.
- `ffi.rs`: `Transfer { device: *mut Device, ctx: *mut c_void, samples: *mut c_void, sample_count: c_int, dropped_samples: u64, sample_type: c_int }`; `SAMPLE_FLOAT32_IQ: c_int = 0`; the calls used: `airspy_list_devices(*mut u64, c_int)`, `open_sn`, `open`, `close`, `get_samplerates(dev, *mut u32, u32)` (len 0 writes the count into the buffer's first element), `set_samplerate(dev, u32)`, `set_sample_type`, `set_freq(dev, u32)`, `start_rx`, `stop_rx`, `is_streaming`, `version_string_read(dev, *mut c_char, u8)`, `set_lna_gain`, `set_mixer_gain`, `set_vga_gain`, `set_lna_agc`, `set_mixer_agc`, `set_linearity_gain`, `set_sensitivity_gain`, `set_rf_bias`, `set_packing` (all `u8`). Success is 0.
- Arguments: `serial` (hex), `rate` (default `2_500_000`), `center` (default `132_100_000`: 7.1 MHz behind the converter).
- `FREQ_RANGE = (24e6, 1800e6)`; `set_center` clamps and rounds to whole Hz.
- The sample type is set to float IQ once, at open; the callback hands `sample_count` `Complex32` to `sink.push(samples, dropped_samples)`.
- `packing` can only change while stopped (`DeviceError::Streaming` otherwise); `live: false`.
- `GainMode` (`gain_mode.rs`): `Linearity`, `Sensitivity`, `Manual`; ids `linearity`, `sensitivity`, `manual`.
- `Gain` (`gain.rs`), pure:

```rust
pub struct Gain { pub mode: GainMode, pub gain: u8, pub lna: u8, pub mixer: u8,
                  pub vga: u8, pub lna_agc: bool, pub mixer_agc: bool }
pub enum GainCall { Linearity(u8), Sensitivity(u8), Lna(u8), Mixer(u8), Vga(u8),
                    LnaAgc(bool), MixerAgc(bool) }
impl Default for Gain  // Linearity, gain 10, lna 7, mixer 7, vga 7, both AGCs off
impl Gain {
    pub fn params(&self) -> Vec<(ParamDesc, ParamValue)>;
    pub fn set(&mut self, id: &str, value: &ParamValue) -> Result<ParamValue, DeviceError>;
    pub fn calls(&self) -> Vec<GainCall>;
}
```

  Params, group `gain`, all `live`: `gain_mode` (Enum), `gain` (Int 0–21), `lna` (Int 0–14), `mixer` (Int 0–15), `vga` (Int 0–15), `lna_agc`, `mixer_agc` (Bool). `set` clamps to the range. `calls()`: in `Linearity`/`Sensitivity` the one preset call; in `Manual` `LnaAgc`, `MixerAgc`, then `Lna` unless its AGC is on, `Mixer` unless its AGC is on, `Vga`.
- The receiver adds `bias_tee` (Bool, off, `advanced`, label "Bias tee (DC on the antenna socket)") and `packing` (Bool, off, `advanced`).

- [ ] **Step 1: Write the failing tests** in `gain.rs`:

```rust
#[test] fn a_preset_is_one_call() {
    assert_eq!(Gain::default().calls(), vec![GainCall::Linearity(10)]);
}
#[test] fn manual_skips_what_an_agc_sets() {
    let mut g = Gain::default();
    g.set("gain_mode", &ParamValue::Enum("manual".into())).unwrap();
    g.set("lna_agc", &ParamValue::Bool(true)).unwrap();
    assert_eq!(g.calls(), vec![GainCall::LnaAgc(true), GainCall::MixerAgc(false),
                               GainCall::Mixer(7), GainCall::Vga(7)]);
}
#[test] fn values_are_clamped_and_reported() {
    let mut g = Gain::default();
    assert_eq!(g.set("gain", &ParamValue::Int(40)).unwrap(), ParamValue::Int(21));
    assert_eq!(g.set("lna", &ParamValue::Int(-3)).unwrap(), ParamValue::Int(0));
    assert_eq!(g.set("lna", &ParamValue::Int(15)).unwrap(), ParamValue::Int(14));
    assert!(matches!(g.set("nope", &ParamValue::Int(1)), Err(DeviceError::UnknownParam(_))));
    assert!(matches!(g.set("gain", &ParamValue::Bool(true)), Err(DeviceError::InvalidValue(..))));
    assert_eq!(g.params().len(), 7);
}
```

  and in `airspy_receiver.rs`: `bad_arguments_are_refused_before_touching_hardware` (`airspy,bogus=1`, `airspy,rate=abc`, `airspy,serial=xyz` each give `InvalidArg`), as the HF+ crate has. (Use the `ParamValue` and `DeviceError` variants as they are really spelled.)
- [ ] **Step 2:** Create the crate skeleton and add `pkgs.airspy` to `flake.nix`; `direnv reload`; run `cargo test -p hugin-dev-airspy` — fails to compile on `Gain`.
- [ ] **Step 3:** Implement `GainMode`, `Gain`, `ffi.rs`, `AirspyDriver`, `AirspyReceiver`; register in `hugind`.
- [ ] **Step 4:** Add `#[ignore] hardware_opens_tunes_and_reports_settings`: enumerate is not empty; default rate 2.5 MS/s is among `sample_rates`; firmware string not empty; `set_center(10e6)` returns `24e6`; `gain` 40 reports `Int(21)`; `params().len() == 9`; `driver.enumerate()` still succeeds while the device is open (the controller does that).
- [ ] **Step 5:** `cargo test --workspace`, `cargo clippy --workspace --all-targets`, `cargo run -p hugind -- --device airspy` with no device attached prints the not-found hint and does not panic.
- [ ] **Step 6:** Commit: "An Airspy R2 backend".

### Task 3: High rates in the simulator, `hugin-ctl rate` and `param`, MS/s

**Files:**
- Modify: `crates/hugin-dev-sim/src/sim_receiver.rs` (`SAMPLE_RATES`), `crates/hugin-ctl/src/main.rs`, `crates/hugin-gtk/src/side_panel/receiver_section.rs` (about line 165)
- Create: `crates/hugin-gtk/src/side_panel/rate_label.rs` (or beside the section's other pure helpers, if it has such a file)

**Interfaces:**
- Produces: `rate_label(hz: f64) -> String`; `hugin-ctl rate HZ`; `hugin-ctl param ID VALUE`.

Decisions:
- Simulator rates: `192_000, 384_000, 768_000, 2_400_000, 2_500_000, 6_000_000, 10_000_000`. Its block length follows the engine's rule for rates above 768 kS/s if a fixed 4096 makes it fall behind real time at 10 MS/s (check with `hugin-ctl stats`).
- `hugin-ctl rate HZ` sends `Command::SetSampleRate`. `hugin-ctl param ID VALUE` looks `ID` up in the snapshot's `device.params` and parses `VALUE` by its `ParamKind` (`true`/`false`/`on`/`off` for Bool, a number for Int and Float, the option's id for Enum); an unknown id lists the ids there are. With no arguments, `param` prints every parameter and its value.

- [ ] **Step 1: Write the failing tests:**

```rust
#[test] fn rates_read_well() {
    assert_eq!(rate_label(768_000.0), "768 kS/s");
    assert_eq!(rate_label(192_000.0), "192 kS/s");
    assert_eq!(rate_label(2_500_000.0), "2.5 MS/s");
    assert_eq!(rate_label(10_000_000.0), "10 MS/s");
}
```

  and, in `hugin-ctl` next to the parser, `parse_param_value` tests: Bool `on` → `Bool(true)`; Int kind with `12` → `Int(12)`; Int kind with `abc` → error naming the id; Enum with an option not offered → error listing the options. In `hugin-engine/tests/stream.rs` style: the simulator at `rate=10000000,realtime=false,samples=2000000` ends with `EndOfStream` and no drops.
- [ ] **Step 2:** Run them — fail.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** `cargo test --workspace`, clippy. Then by hand: `cargo run --release -p hugind -- --device sim,rate=10000000,lo=125000000`, `hugin-ctl param`, `hugin-ctl stats --seconds 2` (no drops), and the MCP `measure_spectrum` reads a simulator tone at its antenna frequency.
- [ ] **Step 5:** Update `CLAUDE.md` (crate list: `hugin-dev-airspy`; `Converted` and `lo=` under "Tuning, the receiver and the view"; `hugin-ctl rate`/`param` in Build) and `README.md`.
- [ ] **Step 6:** Commit: "High rates in the simulator, and rate and parameters from hugin-ctl".

### After the tasks

The R2 is on shack, which this milestone cannot build for yet. The hardware
test and the on-air check (`converter_lo` set against a broadcast carrier)
run as the first step of milestone 2, on the Pi — or now, if the R2 is
moved to fractal.
