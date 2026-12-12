//! Command-line client for the Hugin engine: debugging, scripting and tests.

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use hugin_client::{AudioDecoder, AudioOutput, Client, ServerEvent};
use hugin_proto::WindowKind;
use hugin_proto::{
    AudioCodec, ChannelConfig, ChannelState, ClientMsg, Command, Endpoint, MediaKind, ServerMsg,
    SpectrumConfig, SpectrumFrame, SpectrumSource, StateChange, StreamSpec, Traces,
};
use hugin_types::{ChannelId, DeviceArgs, ParamValue};
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[derive(Debug, Parser)]
#[command(version, about = "Command-line client for the Hugin engine")]
struct Args {
    /// Engine to connect to: unix:PATH or tcp:HOST:PORT. Defaults to the
    /// per-user Unix socket.
    #[arg(long, short, value_name = "ENDPOINT", global = true)]
    connect: Option<Endpoint>,

    #[command(subcommand)]
    action: Action,
}

#[derive(Debug, Subcommand)]
enum Action {
    /// Connect and print the engine's state snapshot.
    Hello,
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
    /// Change a demodulator setting, for example `bandwidth 2400`.
    Param {
        channel: u32,
        name: String,
        value: f64,
    },
    /// Remove a channel.
    Remove { channel: u32 },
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
    let args = Args::parse();
    let endpoint = args.connect.unwrap_or_else(Endpoint::default_unix);
    let (mut client, welcome) = Client::connect(&endpoint, "hugin-ctl").await?;

    match args.action {
        Action::Hello => println!("{welcome:#?}"),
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
                    value: ParamValue::Float(value),
                };
                run_command(&mut client, cmd).await?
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
                samples.clear();
                decoder.decode(&payload, &mut samples);
                sink.push(&samples);
                packets += 1;
            }
            _ => {}
        }
    }
    let (underruns, overflows) = sink.glitches();
    println!(
        "played {packets} packets; sound card asked {} times; {underruns} underruns, {overflows} overflows",
        sink.callbacks()
    );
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

/// Writes 48 kHz, 16-bit, mono PCM as a WAV file.
fn write_wav(path: &std::path::Path, pcm: &[u8]) -> std::io::Result<()> {
    const SAMPLE_RATE: u32 = 48_000;
    let mut file = Vec::with_capacity(44 + pcm.len());
    file.extend_from_slice(b"RIFF");
    file.extend_from_slice(&(36 + pcm.len() as u32).to_le_bytes());
    file.extend_from_slice(b"WAVEfmt ");
    file.extend_from_slice(&16u32.to_le_bytes());
    file.extend_from_slice(&1u16.to_le_bytes()); // PCM
    file.extend_from_slice(&1u16.to_le_bytes()); // mono
    file.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    file.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes()); // bytes per second
    file.extend_from_slice(&2u16.to_le_bytes()); // bytes per frame
    file.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    file.extend_from_slice(b"data");
    file.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
    file.extend_from_slice(pcm);
    std::fs::write(path, file)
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
