//! Command-line client for the Hugin engine: debugging, scripting and tests.

mod audio;
mod bandplan;
mod channel;
mod conditions;
mod data;
mod device;
mod engine;
mod engines;
mod key;
mod param_arg;
mod ping;
mod spectrum;
mod stats;
mod watch;

use anyhow::{Context, Result};
use bandplan::BandplanAction;
use channel::ChannelAction;
use clap::{Parser, Subcommand};
use data::DataAction;
use engine::Engine;
use hugin_client::EngineRef;
use hugin_proto::Command;
use hugin_types::{DeviceArgs, Location};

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
    Stats(stats::StatsArgs),
    /// Measure the round-trip time to the engine.
    Ping {
        #[arg(long, short = 'n', default_value_t = 4)]
        count: u32,
    },
    /// Print every message the engine sends, until interrupted.
    Watch,
    /// Change the settings of the wideband spectrum. What is left out stays
    /// as it is.
    SetSpectrum(spectrum::SetSpectrumArgs),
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
    Param(device::ParamArgs),
    /// Create, change and remove receive channels.
    Channel {
        #[command(subcommand)]
        action: ChannelAction,
    },
    /// Record a channel's audio to a WAV file (48 kHz, 16-bit, mono).
    Audio(audio::RecordArgs),
    /// Play a channel's audio through the sound card.
    Listen(audio::ListenArgs),
    /// Print the spectrum as CSV: frequency in Hz and the highest level in
    /// dBFS seen in each bin over the collected frames.
    Spectrum(spectrum::SpectrumArgs),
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
    /// schedules and the space weather. Needs no engine.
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
    Engines(engines::EnginesArgs),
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
    // Made by the commands that are about an engine, and only by them.
    let engine = || Engine::connect(args.connect, args.accept_new);
    match args.action {
        Action::Bandplan { region, action } => bandplan::run(region, action),
        Action::Data { action } => data::run(action),
        Action::Key { action } => key::run(action),
        Action::Engines(args) => engines::run(args).await,
        Action::Conditions { location, region } => {
            let place = match location {
                Some(place) => place,
                None => engine().await?.welcome.snapshot.location.context(
                    "the engine has not been told where the receiver is: \
                     hugin-ctl location 57.71,11.97, or give --location",
                )?,
            };
            conditions::run(place, region);
            Ok(())
        }
        Action::Hello => {
            println!("{:#?}", engine().await?.welcome);
            Ok(())
        }
        Action::Stats(args) => stats::run(&mut engine().await?, args).await,
        Action::Ping { count } => ping::run(&mut engine().await?, count).await,
        Action::Watch => watch::run(&mut engine().await?).await,
        Action::SetSpectrum(args) => spectrum::set(&mut engine().await?, args).await,
        Action::Spectrum(args) => spectrum::print(&mut engine().await?, args).await,
        Action::Open { device } => engine().await?.command(Command::OpenDevice(device)).await,
        Action::Close => engine().await?.command(Command::CloseDevice).await,
        Action::Start => engine().await?.command(Command::StartStream).await,
        Action::Stop => engine().await?.command(Command::StopStream).await,
        Action::Center { hz } => engine().await?.command(Command::SetCenter(hz)).await,
        Action::Rate { hz } => engine().await?.command(Command::SetSampleRate(hz)).await,
        Action::Param(args) => device::param(&mut engine().await?, args).await,
        Action::Location { place } => device::location(&mut engine().await?, place).await,
        Action::Channel { action } => channel::run(&mut engine().await?, action).await,
        Action::Listen(args) => audio::listen(&mut engine().await?, args).await,
        Action::Audio(args) => audio::record(&mut engine().await?, args).await,
    }
}
