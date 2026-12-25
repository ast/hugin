//! Command-line client for the Hugin engine: debugging, scripting and tests.

mod bandplan;
mod conditions;
mod data;
mod key;
mod param_arg;

use anyhow::{Context, Result, anyhow, bail};
use bandplan::BandplanAction;
use clap::{Parser, Subcommand};
use data::DataAction;
use hugin_client::{
    AudioDecoder, AudioOutput, AudioTimeline, Client, EngineRef, JitterMeter, NetConfig,
    ServerEvent, write_wav,
};
use hugin_proto::WindowKind;
use hugin_proto::{
    AudioCodec, ChannelConfig, ChannelState, ClientMsg, Command, Endpoint, EngineStats, MediaKind,
    ServerMsg, SpectrumConfig, SpectrumFrame, SpectrumSource, StateChange, StreamSpec, Traces,
};
use hugin_types::{ChannelId, DeviceArgs, FilterPreset, Location, ParamValue};
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[derive(Debug, Parser)]
#[command(version, about = "Command-line client for the Hugin engine")]
struct Args {
    /// Engine to connect to: unix:PATH, quic:HOST:PORT, or the name an
    /// engine announces itself under on the local network (see `engines`).
    /// Defaults to the per-user Unix socket.
    #[arg(long, short, value_name = "ENGINE", global = true)]
    connect: Option<EngineRef>,

    /// Trust an engine on another machine that has not been met before,
    /// and remember its key. Without this such an engine is refused, with
    /// its key's fingerprint: compare that with what the engine says of
    /// itself before trusting it.
    #[arg(long, global = true)]
    accept_new: bool,

    #[command(subcommand)]
    action: Action,
}

#[derive(Debug, Subcommand)]
enum Action {
    /// Connect and print the engine's state snapshot.
    Hello,
    /// Print the engine's statistics: clients, samples delivered and lost,
    /// and what each DSP thread costs. With --seconds, what changed over
    /// that time, as rates.
    Stats {
        #[arg(long, value_name = "SECONDS")]
        seconds: Option<f64>,
    },
    /// Measure the round-trip time to the engine.
    Ping {
        #[arg(long, short = 'n', default_value_t = 4)]
        count: u32,
    },
    /// Print every message the engine sends, until interrupted.
    Watch,
    /// Change the settings of the wideband spectrum. What is left out stays
    /// as it is.
    SetSpectrum {
        /// FFT length, a power of two. Frequency resolution is the sample
        /// rate divided by this; each row covers this many samples.
        #[arg(long)]
        fft_size: Option<u32>,
        /// Rows per second. Rows are this many apart in samples whatever
        /// the FFT length, so long FFTs overlap.
        #[arg(long)]
        rate: Option<f32>,
        #[arg(long, value_enum)]
        window: Option<WindowArg>,
    },
    /// Open a receiver: DRIVER or DRIVER,KEY=VALUE,... (for example "sim").
    Open { device: DeviceArgs },
    /// Close the open receiver.
    Close,
    /// Start streaming from the open receiver.
    Start,
    /// Stop streaming.
    Stop,
    /// Tune the receiver's centre frequency, in Hz.
    Center { hz: f64 },
    /// Set the receiver's sample rate, in Hz (one of those `hello` lists).
    Rate { hz: f64 },
    /// Show the receiver's settings, or set one: `param gain 12`,
    /// `param bias_tee off`, `param converter_lo 124998700`.
    Param {
        id: Option<String>,
        value: Option<String>,
    },
    /// Create, change and remove receive channels.
    Channel {
        #[command(subcommand)]
        action: ChannelAction,
    },
    /// Record a channel's audio to a WAV file (48 kHz, 16-bit, mono).
    Audio {
        /// Channel id, as printed by `channel add` and `channel list`.
        channel: u32,
        /// Where to write the recording.
        #[arg(long, value_name = "FILE")]
        wav: PathBuf,
        #[arg(long, default_value_t = 5.0)]
        seconds: f64,
    },
    /// Play a channel's audio through the sound card.
    Listen {
        /// Channel id, as printed by `channel add` and `channel list`.
        channel: u32,
        /// Linear gain; 1 plays the audio as the engine delivers it.
        #[arg(long, default_value_t = 0.5)]
        volume: f32,
        /// Stop after this many seconds instead of playing until interrupted.
        #[arg(long)]
        seconds: Option<f64>,
        /// Use Opus at this bit rate instead of uncompressed audio.
        #[arg(long, value_name = "BITS_PER_SECOND")]
        opus: Option<u32>,
    },
    /// Print the spectrum as CSV: frequency in Hz and the highest level in
    /// dBFS seen in each bin over the collected frames.
    Spectrum {
        /// Lower edge in Hz. Defaults to the lower edge of the receiver's band.
        #[arg(long)]
        lo: Option<f64>,
        /// Upper edge in Hz. Defaults to the upper edge of the receiver's band.
        #[arg(long)]
        hi: Option<f64>,
        #[arg(long, default_value_t = 1024)]
        bins: u16,
        /// Number of frames to collect.
        #[arg(long, default_value_t = 10)]
        frames: u32,
        #[arg(long, default_value_t = 20)]
        fps: u8,
    },
    /// Look things up in the band plan: bands, their segments and known
    /// stations. Needs no engine.
    Bandplan {
        /// ITU region whose band plan is used: 1 (Europe, Africa), 2 (the
        /// Americas) or 3 (Asia, Oceania).
        #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u8).range(1..=3))]
        region: u8,
        #[command(subcommand)]
        action: BandplanAction,
    },
    /// Show or set where the receiver's antenna is. Without PLACE, prints
    /// it. PLACE is LATITUDE,LONGITUDE in degrees (57.71,11.97) or a
    /// Maidenhead locator (JO57xr); `none` forgets it.
    Location {
        #[arg(allow_hyphen_values = true)]
        place: Option<String>,
    },
    /// The sun, the space weather and a rough guess at which bands carry,
    /// at the receiver's location.
    Conditions {
        /// Use this place instead of asking the engine for the receiver's.
        #[arg(long, value_name = "PLACE", allow_hyphen_values = true)]
        location: Option<Location>,
        /// ITU region whose bands are rated.
        #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u8).range(1..=3))]
        region: u8,
    },
    /// Fetch what Hugin knows from elsewhere: the season's broadcast
    /// schedules. Needs no engine.
    Data {
        #[command(subcommand)]
        action: DataAction,
    },
    /// The key this user's clients show to engines. Needs no engine.
    Key {
        #[command(subcommand)]
        action: key::KeyAction,
    },
    /// List the engines that announce themselves on the local network:
    /// name, address, protocol version and the fingerprint of the key
    /// each says it has.
    Engines {
        /// How long to listen for answers.
        #[arg(long, default_value_t = 2.0)]
        seconds: f64,
    },
}

#[derive(Debug, Clone, Copy, clap::ValueEnum)]
enum WindowArg {
    Hann,
    Hamming,
    BlackmanHarris,
}

#[derive(Debug, Subcommand)]
enum ChannelAction {
    /// List the channels.
    List,
    /// Create a channel and print its id.
    Add {
        /// Frequency in Hz: the carrier, or the suppressed carrier for
        /// sideband modes.
        freq: f64,
        /// Demodulator: am, usb, lsb, cw, or a full plugin id.
        #[arg(default_value = "usb")]
        demod: String,
    },
    /// Move a channel to another frequency, in Hz.
    Freq { channel: u32, freq: f64 },
    /// Change a channel's demodulator.
    Demod { channel: u32, demod: String },
    /// Change a demodulator setting, for example `bandwidth 2400` or
    /// `shape sharp`.
    Param {
        channel: u32,
        name: String,
        /// A number, `true` or `false`, or a word.
        value: String,
    },
    /// Set a channel's filter to one of its demodulator's presets, for
    /// example `2.4k`. Without a name, lists the presets.
    Preset { channel: u32, name: Option<String> },
    /// Remove a channel.
    Remove { channel: u32 },
}

async fn engine_stats(client: &mut Client) -> Result<EngineStats> {
    const REQ: u32 = 1;
    client.send(&ClientMsg::Stats { req: REQ }).await?;
    loop {
        if let ServerMsg::Stats { req: REQ, stats } = next_msg(client).await? {
            return Ok(*stats);
        }
    }
}

/// What changed between two statistics, per second.
fn print_rates(first: &EngineStats, second: &EngineStats) {
    let seconds = (second.uptime_us.saturating_sub(first.uptime_us)) as f64 * 1e-6;
    let (Some(before), Some(after)) = (&first.stream, &second.stream) else {
        println!("no receiver is streaming");
        return;
    };
    if seconds <= 0.0 {
        return;
    }
    let per_s = |later: u64, earlier: u64| later.saturating_sub(earlier) as f64 / seconds;
    println!(
        "samples: {:.0}/s delivered ({:.2} of the sample rate), {:.0}/s lost",
        per_s(after.delivered_samples, before.delivered_samples),
        per_s(after.delivered_samples, before.delivered_samples) / after.sample_rate,
        per_s(after.lost_samples, before.lost_samples),
    );
    for worker in &after.workers {
        let Some(earlier) = before.workers.iter().find(|w| w.name == worker.name) else {
            continue;
        };
        println!(
            "{:<12} {:5.1} % of a core, {:5.1} % busy, {:.0} samples/s dropped",
            worker.name,
            per_s(worker.cpu_ns, earlier.cpu_ns) / 1e7,
            per_s(worker.busy_ns, earlier.busy_ns) / 1e7,
            per_s(worker.dropped_samples, earlier.dropped_samples),
        );
    }
    for client in &second.clients {
        println!(
            "client {} '{}': {} spectrum rows and {} audio packets missed in all",
            client.id, client.name, client.spectrum_rows_missed, client.audio_packets_missed
        );
    }
}

/// The preset with a label, however it was typed: `2.4k` finds `2.4 k`.
fn find_preset<'a>(presets: &'a [FilterPreset], name: &str) -> Option<&'a FilterPreset> {
    let plain = |text: &str| text.replace(' ', "").to_lowercase();
    presets
        .iter()
        .find(|preset| plain(&preset.label) == plain(name))
}

/// Short names stand for the built-in demodulators.
fn demod_id(name: &str) -> String {
    if name.contains('.') {
        name.to_string()
    } else {
        format!("hugin.demod.{}", name.to_lowercase())
    }
}

fn print_channel(channel: &ChannelState) {
    println!(
        "{}  {:.0} Hz  {}  {:?}  passband {:+.0}..{:+.0} Hz",
        channel.id,
        channel.freq_hz,
        channel.demod,
        channel.status,
        channel.passband.0,
        channel.passband.1
    );
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    // Written to a pipe whose reader has what it wanted (`| head`,
    // `| grep -q`), the program ends quietly, as others do.
    // SAFETY: the default disposition replaces Rust's "ignore"; no
    // handler of ours is installed or removed.
    unsafe {
        let _ = nix::sys::signal::signal(
            nix::sys::signal::Signal::SIGPIPE,
            nix::sys::signal::SigHandler::SigDfl,
        );
    }
    let args = Args::parse();
    // The one thing that is not about an engine.
    match args.action {
        Action::Bandplan { region, action } => return bandplan::run(region, action),
        Action::Data { action } => return data::run(action),
        Action::Key { action } => return key::run(action),
        Action::Engines { seconds } => return engines(seconds).await,
        // With a place given there is nothing to ask an engine.
        Action::Conditions {
            location: Some(place),
            region,
        } => {
            conditions::run(place, region);
            return Ok(());
        }
        _ => {}
    }
    let engine = args
        .connect
        .unwrap_or_else(|| EngineRef::At(Endpoint::default_unix()));
    let config = NetConfig {
        accept_new: args.accept_new,
        ..NetConfig::for_user()
    };
    let (mut client, welcome) =
        Client::connect_to(&engine, "hugin-ctl", Duration::from_secs(3), &config).await?;
    if client.met_now()
        && let Some(key) = client.engine_key()
    {
        // Said once, as ssh says it of a host it has not met.
        eprintln!(
            "hugin-ctl: met the engine at {engine} for the first time; its key is {} and is now remembered",
            key.fingerprint()
        );
    }

    match args.action {
        Action::Bandplan { .. }
        | Action::Data { .. }
        | Action::Key { .. }
        | Action::Engines { .. } => {
            unreachable!("carried out before connecting")
        }
        Action::Hello => println!("{welcome:#?}"),
        Action::Stats { seconds } => {
            let first = engine_stats(&mut client).await?;
            match seconds {
                None => println!("{first:#?}"),
                Some(seconds) => {
                    tokio::time::sleep(Duration::from_secs_f64(seconds.max(0.0))).await;
                    let second = engine_stats(&mut client).await?;
                    print_rates(&first, &second);
                }
            }
        }
        Action::Ping { count } => {
            for seq in 0..count {
                let sent = Instant::now();
                client.send(&ClientMsg::Ping(seq as u64)).await?;
                loop {
                    match next_msg(&mut client).await? {
                        ServerMsg::Pong(value) if value == seq as u64 => break,
                        _ => continue,
                    }
                }
                println!("pong {seq}: {:.3} ms", sent.elapsed().as_secs_f64() * 1e3);
                if seq + 1 < count {
                    tokio::time::sleep(Duration::from_millis(200)).await;
                }
            }
        }
        Action::Watch => {
            println!(
                "connected as client {} at revision {}",
                welcome.client_id, welcome.revision
            );
            while let Some(event) = client.recv().await? {
                match event {
                    ServerEvent::Msg(msg) => println!("{msg:?}"),
                    ServerEvent::Media(header, payload) => {
                        println!("{header:?} + {} bytes", payload.len())
                    }
                }
            }
            println!("engine closed the connection");
        }
        Action::SetSpectrum {
            fft_size,
            rate,
            window,
        } => {
            let current = welcome.snapshot.spectrum;
            let config = SpectrumConfig {
                fft_size: fft_size.unwrap_or(current.fft_size),
                rows_per_s: rate.unwrap_or(current.rows_per_s),
                window: window.map_or(current.window, |window| match window {
                    WindowArg::Hann => WindowKind::Hann,
                    WindowArg::Hamming => WindowKind::Hamming,
                    WindowArg::BlackmanHarris => WindowKind::BlackmanHarris,
                }),
            };
            run_command(&mut client, Command::SetSpectrum(config)).await?;
            println!("{config:?}");
        }
        Action::Open { device } => run_command(&mut client, Command::OpenDevice(device)).await?,
        Action::Close => run_command(&mut client, Command::CloseDevice).await?,
        Action::Start => run_command(&mut client, Command::StartStream).await?,
        Action::Stop => run_command(&mut client, Command::StopStream).await?,
        Action::Center { hz } => run_command(&mut client, Command::SetCenter(hz)).await?,
        Action::Rate { hz } => run_command(&mut client, Command::SetSampleRate(hz)).await?,
        Action::Param { id, value } => {
            let device = welcome
                .snapshot
                .device
                .as_ref()
                .ok_or_else(|| anyhow!("no receiver is open"))?;
            let Some(id) = id else {
                for (desc, value) in &device.params {
                    let unit = desc.unit.as_deref().unwrap_or_default();
                    println!(
                        "{:<16} {} {unit}  ({})",
                        desc.id,
                        param_arg::show_param_value(value),
                        desc.label
                    );
                }
                return Ok(());
            };
            let (desc, current) = device
                .params
                .iter()
                .find(|(desc, _)| desc.id == id)
                .ok_or_else(|| {
                    let ids: Vec<&str> = device
                        .params
                        .iter()
                        .map(|(desc, _)| desc.id.as_str())
                        .collect();
                    anyhow!(
                        "the receiver has no setting '{id}'; it has {}",
                        ids.join(", ")
                    )
                })?;
            match value {
                None => println!("{}", param_arg::show_param_value(current)),
                Some(text) => {
                    let value =
                        param_arg::parse_param_value(desc, &text).map_err(|e| anyhow!(e))?;
                    run_command(&mut client, Command::SetDeviceParam { id, value }).await?;
                }
            }
        }
        Action::Location { place: None } => match welcome.snapshot.location {
            Some(place) => println!("{place}"),
            None => println!("not set: hugin-ctl location 57.71,11.97, or hugind --location"),
        },
        Action::Location { place: Some(place) } => {
            let place = match place.as_str() {
                "none" => None,
                place => Some(
                    place
                        .parse::<Location>()
                        .map_err(|reason| anyhow!(reason))?,
                ),
            };
            run_command(&mut client, Command::SetLocation(place)).await?;
        }
        Action::Conditions { region, .. } => match welcome.snapshot.location {
            Some(place) => conditions::run(place, region),
            None => bail!(
                "the engine has not been told where the receiver is: \
                 hugin-ctl location 57.71,11.97, or give --location"
            ),
        },
        Action::Channel { action } => match action {
            ChannelAction::List => welcome.snapshot.channels.iter().for_each(print_channel),
            ChannelAction::Add { freq, demod } => {
                let config = ChannelConfig {
                    freq_hz: freq,
                    demod: demod_id(&demod),
                };
                client
                    .send(&ClientMsg::Cmd {
                        req: 1,
                        cmd: Command::CreateChannel(config),
                    })
                    .await?;
                // The new channel is announced to everyone; ours is the one
                // this client caused.
                let (mut created, mut done) = (None, false);
                while created.is_none() || !done {
                    match next_msg(&mut client).await? {
                        ServerMsg::CmdResult { req: 1, result } => {
                            if let Err(reason) = result {
                                bail!("the engine refused the command: {reason}");
                            }
                            done = true;
                        }
                        ServerMsg::State {
                            origin,
                            change: StateChange::ChannelAdded(channel),
                            ..
                        } if origin == Some(welcome.client_id) => created = Some(channel),
                        _ => {}
                    }
                }
                print_channel(&created.expect("loop ends with a channel"));
            }
            ChannelAction::Freq { channel, freq } => {
                run_command(
                    &mut client,
                    Command::SetChannelFreq(ChannelId(channel), freq),
                )
                .await?
            }
            ChannelAction::Demod { channel, demod } => {
                let cmd = Command::SetChannelDemod(ChannelId(channel), demod_id(&demod));
                run_command(&mut client, cmd).await?
            }
            ChannelAction::Param {
                channel,
                name,
                value,
            } => {
                let cmd = Command::SetChannelParam {
                    channel: ChannelId(channel),
                    id: name,
                    value: ParamValue::from_text(&value),
                };
                run_command(&mut client, cmd).await?
            }
            ChannelAction::Preset { channel, name } => {
                let state = welcome
                    .snapshot
                    .channels
                    .iter()
                    .find(|state| state.id == ChannelId(channel))
                    .with_context(|| format!("there is no channel {channel}"))?;
                let presets = welcome
                    .demods
                    .iter()
                    .find(|demod| demod.id == state.demod)
                    .map_or(&[][..], |demod| &demod.presets);
                let Some(name) = name else {
                    for preset in presets {
                        println!("{}", preset.label);
                    }
                    return Ok(());
                };
                let preset = find_preset(presets, &name).with_context(|| {
                    let labels: Vec<&str> =
                        presets.iter().map(|preset| preset.label.as_str()).collect();
                    format!("no preset '{name}'; there are: {}", labels.join(", "))
                })?;
                for (id, value) in &preset.values {
                    let cmd = Command::SetChannelParam {
                        channel: ChannelId(channel),
                        id: id.clone(),
                        value: value.clone(),
                    };
                    run_command(&mut client, cmd).await?;
                }
            }
            ChannelAction::Remove { channel } => {
                run_command(&mut client, Command::RemoveChannel(ChannelId(channel))).await?
            }
        },
        Action::Listen {
            channel,
            volume,
            seconds,
            opus,
        } => {
            let codec = opus.map_or(AudioCodec::Pcm16, |bitrate| AudioCodec::Opus { bitrate });
            listen(&mut client, ChannelId(channel), codec, volume, seconds).await?;
        }
        Action::Audio {
            channel,
            wav,
            seconds,
        } => {
            let samples = record_audio(&mut client, ChannelId(channel), seconds).await?;
            write_wav(&wav, &samples)
                .with_context(|| format!("could not write {}", wav.display()))?;
            println!(
                "wrote {:.1} s of audio to {}",
                samples.len() as f64 / 96_000.0,
                wav.display()
            );
        }
        Action::Spectrum {
            lo,
            hi,
            bins,
            frames,
            fps,
        } => {
            let device = welcome.snapshot.device.context("no device is open")?;
            if !device.streaming {
                bail!("the device is not streaming; run `hugin-ctl start` first");
            }
            let f_lo = lo.unwrap_or(device.center_hz - device.sample_rate / 2.0);
            let f_hi = hi.unwrap_or(device.center_hz + device.sample_rate / 2.0);
            let peaks = collect_spectrum(&mut client, f_lo, f_hi, bins, frames, fps).await?;

            println!("freq_hz,max_dbfs");
            let bin_width = (f_hi - f_lo) / bins as f64;
            for (bin, peak) in peaks.iter().enumerate() {
                let freq = f_lo + (bin as f64 + 0.5) * bin_width;
                match SpectrumFrame::dequantize(*peak) {
                    Some(db) => println!("{freq:.1},{db:.1}"),
                    None => println!("{freq:.1},"),
                }
            }
        }
    }
    Ok(())
}

/// Subscribes to the spectrum and returns the highest level seen per bin
/// over `frames` frames, as quantised levels.
async fn collect_spectrum(
    client: &mut Client,
    f_lo: f64,
    f_hi: f64,
    bins: u16,
    frames: u32,
    fps: u8,
) -> Result<Vec<u8>> {
    const SUB: u32 = 1;
    let spec = StreamSpec::Spectrum {
        source: SpectrumSource::Wideband,
        f_lo,
        f_hi,
        bins,
        max_fps: fps,
        traces: Traces::MAX,
    };
    client
        .send(&ClientMsg::Subscribe { sub: SUB, spec })
        .await?;

    let mut peaks = vec![SpectrumFrame::NO_DATA; bins as usize];
    let mut collected = 0;
    while collected < frames {
        let event = tokio::time::timeout(Duration::from_secs(5), client.recv())
            .await
            .context("no spectrum arrived within 5 seconds")??
            .context("the engine closed the connection")?;
        match event {
            ServerEvent::Msg(ServerMsg::SubResult {
                sub: SUB,
                result: Err(reason),
            }) => {
                bail!("the engine refused the subscription: {reason}")
            }
            ServerEvent::Media(header, payload)
                if header.sub == SUB && header.kind == MediaKind::Spectrum =>
            {
                let frame = SpectrumFrame::decode(payload)?;
                for (peak, &level) in peaks.iter_mut().zip(frame.trace(0)) {
                    *peak = (*peak).max(level);
                }
                collected += 1;
            }
            _ => {}
        }
    }
    Ok(peaks)
}

/// Plays a channel through the sound card, for `seconds` or until the
/// connection ends, and reports how playback went.
async fn listen(
    client: &mut Client,
    channel: ChannelId,
    codec: AudioCodec,
    volume: f32,
    seconds: Option<f64>,
) -> Result<()> {
    const SUB: u32 = 1;
    let output = AudioOutput::open().map_err(anyhow::Error::msg)?;
    let sink = output.sink();
    sink.set_volume(volume);
    let mut decoder = AudioDecoder::new(codec).map_err(anyhow::Error::msg)?;
    let spec = StreamSpec::Audio { channel, codec };
    client
        .send(&ClientMsg::Subscribe { sub: SUB, spec })
        .await?;

    let deadline = seconds.map(|s| Instant::now() + Duration::from_secs_f64(s.max(0.0)));
    let (mut samples, mut packets) = (Vec::new(), 0u64);
    let mut timeline = AudioTimeline::new();
    let mut meter = JitterMeter::new();
    let mut cushion_ms = *JitterMeter::CUSHION_MS.start();
    // The level of the signal, as the engine told it last.
    let mut level = None;
    while deadline.is_none_or(|deadline| Instant::now() < deadline) {
        let event = tokio::time::timeout(Duration::from_secs(5), client.recv())
            .await
            .context("no audio arrived within 5 seconds; is the receiver streaming and the channel in its band?")??
            .context("the engine closed the connection")?;
        match event {
            ServerEvent::Msg(ServerMsg::SubResult {
                sub: SUB,
                result: Err(reason),
            }) => {
                bail!("the engine refused the subscription: {reason}")
            }
            ServerEvent::Media(header, payload)
                if header.sub == SUB && header.kind == MediaKind::Audio =>
            {
                level = header.level_dbfs().or(level);
                let hole = header.flags & hugin_proto::MediaHeader::FLAG_DISCONTINUITY != 0;
                meter.packet(header.t, std::time::Instant::now());
                samples.clear();
                timeline.push(header.t, hole, &payload, &mut decoder, &mut samples);
                sink.push(&samples);
                packets += 1;
                if packets.is_multiple_of(50) && meter.cushion_ms().abs_diff(cushion_ms) >= 10 {
                    cushion_ms = meter.cushion_ms();
                    sink.set_cushion_ms(cushion_ms);
                }
            }
            _ => {}
        }
    }
    let (underruns, overflows) = sink.glitches();
    println!(
        "played {packets} packets; sound card asked {} times; {underruns} underruns, {overflows} overflows",
        sink.callbacks()
    );
    println!(
        "{} packets lost on the way and filled in, {} came too late; \
         arrival uneven by {:.1} ms, {cushion_ms} ms kept in hand",
        timeline.concealed(),
        timeline.late(),
        meter.jitter_ms()
    );
    if let Some(dbfs) = level {
        println!("signal level {dbfs:.1} dBFS");
    }
    if let Some(error) = sink.error() {
        bail!("the sound card reported: {error}");
    }
    Ok(())
}

/// Collects `seconds` of a channel's audio as 16-bit PCM bytes.
async fn record_audio(client: &mut Client, channel: ChannelId, seconds: f64) -> Result<Vec<u8>> {
    const SUB: u32 = 1;
    let spec = StreamSpec::Audio {
        channel,
        codec: AudioCodec::Pcm16,
    };
    client
        .send(&ClientMsg::Subscribe { sub: SUB, spec })
        .await?;

    let wanted = (seconds.max(0.0) * 96_000.0) as usize;
    let mut pcm = Vec::with_capacity(wanted);
    while pcm.len() < wanted {
        let event = tokio::time::timeout(Duration::from_secs(5), client.recv())
            .await
            .context("no audio arrived within 5 seconds; is the receiver streaming and the channel in its band?")??
            .context("the engine closed the connection")?;
        match event {
            ServerEvent::Msg(ServerMsg::SubResult {
                sub: SUB,
                result: Err(reason),
            }) => {
                bail!("the engine refused the subscription: {reason}")
            }
            ServerEvent::Media(header, payload)
                if header.sub == SUB && header.kind == MediaKind::Audio =>
            {
                pcm.extend_from_slice(&payload)
            }
            _ => {}
        }
    }
    pcm.truncate(wanted & !1);
    Ok(pcm)
}

/// Sends one command and waits for its result.
async fn run_command(client: &mut Client, cmd: Command) -> Result<()> {
    const REQ: u32 = 1;
    client.send(&ClientMsg::Cmd { req: REQ, cmd }).await?;
    loop {
        if let ServerMsg::CmdResult { req: REQ, result } = next_msg(client).await? {
            return match result {
                Ok(()) => Ok(()),
                Err(reason) => bail!("the engine refused the command: {reason}"),
            };
        }
    }
}

/// The next control message, skipping media frames.
async fn next_msg(client: &mut Client) -> Result<ServerMsg> {
    loop {
        match client
            .recv()
            .await?
            .context("the engine closed the connection")?
        {
            ServerEvent::Msg(msg) => return Ok(msg),
            ServerEvent::Media(..) => continue,
        }
    }
}

/// Prints the engines that answer on the local network within `seconds`.
async fn engines(seconds: f64) -> Result<()> {
    let wait = Duration::from_secs_f64(seconds.clamp(0.1, 60.0));
    let mut found = tokio::task::spawn_blocking(move || hugin_client::discover(wait)).await??;
    found.sort_by(|a, b| a.name.cmp(&b.name));
    if found.is_empty() {
        println!("no engine announces itself on this network (hugind --announce does)");
        return Ok(());
    }
    for engine in found {
        let proto = match engine.proto {
            Some(proto) if proto == hugin_proto::PROTO_VERSION => format!("protocol {proto}"),
            Some(proto) => format!(
                "protocol {proto}, not this program's {}",
                hugin_proto::PROTO_VERSION
            ),
            None => "protocol not told".to_string(),
        };
        println!(
            "{}  {}  {proto}  {}",
            engine.name,
            engine.endpoint,
            engine.fingerprint.as_deref().unwrap_or("no key told")
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_by_name() {
        let presets = [
            FilterPreset {
                label: "2.4 k".into(),
                values: Vec::new(),
            },
            FilterPreset {
                label: "Wide".into(),
                values: Vec::new(),
            },
        ];
        assert_eq!(find_preset(&presets, "2.4k").unwrap().label, "2.4 k");
        assert_eq!(find_preset(&presets, "wide").unwrap().label, "Wide");
        assert!(find_preset(&presets, "3k").is_none());
    }
}
