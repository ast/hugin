//! The Hugin engine daemon.

mod announcement;
mod door;
mod listeners;
mod standby;

use announcement::Announcement;
use anyhow::{Context, Result, anyhow};
use clap::Parser;
use door::Door;
use hugin_dev_sim::SimDriver;
use hugin_device::Driver;
use hugin_engine::{Engine, EngineConfig};
use hugin_net::Identity;
use hugin_proto::{Command, Endpoint};
use hugin_types::{DeviceArgs, Location};
use listeners::Listeners;
use standby::Standby;
use std::path::PathBuf;
use std::time::Duration;
use tokio::signal::unix::{SignalKind, signal};
use tracing::{info, warn};

#[derive(Debug, Parser)]
#[command(version, about = "Hugin SDR engine daemon")]
struct Args {
    /// Where to listen: unix:PATH, or quic:HOST:PORT for clients on other
    /// machines (quic:0.0.0.0:7373 for every interface). May be given
    /// several times. Defaults to the per-user Unix socket. QUIC is
    /// encrypted, and each end shows a key of its own: only clients whose
    /// keys are in the file of authorised keys are let in.
    #[arg(long, value_name = "ENDPOINT")]
    listen: Vec<Endpoint>,

    /// The keys of the clients let in over QUIC, one to a line:
    /// "ed25519 BASE64 NAME", or "ed25519 BASE64 NAME listen" for one
    /// that may listen but not command. A client shows its line with
    /// `hugin-ctl key show`, and one that is refused is told it. The file
    /// is read anew for every client that comes. Defaults to
    /// ~/.config/hugin/authorized_keys.
    #[arg(long, value_name = "FILE", conflicts_with = "allow_anyone")]
    authorized_keys: Option<PathBuf>,

    /// Let in whoever reaches a QUIC listener, with full control. Only
    /// for a network that is all yours.
    #[arg(long)]
    allow_anyone: bool,

    /// Receiver to open and start at launch: DRIVER or
    /// DRIVER,KEY=VALUE,... (for example "sim", "sim,rate=192000", "airspyhf", or
    /// "airspy,lo=125000000" for an Airspy behind a 125 MHz up-converter).
    /// Without it the engine waits for a client to open a device.
    #[arg(long, value_name = "DEVICE")]
    device: Option<DeviceArgs>,

    /// Announce the engine on the local network by mDNS, under NAME or
    /// else this machine's name, so that clients can find it. Needs a QUIC
    /// listener.
    #[arg(long, value_name = "NAME", num_args = 0..=1)]
    announce: Option<Option<String>>,

    /// Where the receiver's antenna is: LATITUDE,LONGITUDE in degrees
    /// (57.71,11.97; south and west negative) or a Maidenhead locator
    /// (JO57xr). Clients use it for what depends on the place, such as
    /// whether it is day there and which bands are likely open.
    #[arg(long, value_name = "PLACE", allow_hyphen_values = true)]
    location: Option<Location>,

    /// How many seconds a started receiver may stream without anybody
    /// taking its spectrum or a channel's audio before it is put in
    /// standby, to be started again when somebody does; "never" keeps
    /// it streaming. A client that is connected but takes neither does
    /// not count.
    #[arg(long, value_name = "SECONDS", default_value = "30")]
    standby: Standby,
}

/// The receiver backends built into this daemon.
fn drivers() -> Vec<Box<dyn Driver>> {
    let mut drivers: Vec<Box<dyn Driver>> = vec![Box::new(SimDriver)];
    #[cfg(feature = "airspy")]
    drivers.push(Box::new(hugin_dev_airspy::AirspyDriver));
    #[cfg(feature = "airspyhf")]
    drivers.push(Box::new(hugin_dev_airspyhf::AirspyHfDriver));
    drivers
}

fn main() -> Result<()> {
    let args = Args::parse();
    // RUST_LOG chooses what is logged, for example `hugin_engine=debug`.
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .init();

    // The runtime moves bytes and does each client's own share: reducing
    // spectrum rows to its columns and encoding its audio. The wideband
    // DSP runs on the engine's own threads.
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("hugin-net")
        .enable_all()
        .build()
        .context("could not start the tokio runtime")?;
    runtime.block_on(run(args))
}

async fn run(args: Args) -> Result<()> {
    let endpoints = if args.listen.is_empty() {
        vec![Endpoint::default_unix()]
    } else {
        args.listen
    };
    let config = EngineConfig {
        standby_after: args.standby.0,
    };
    let engine = Engine::start_with(drivers(), hugin_plugins::registry(), config);
    let door = Door {
        allow_anyone: args.allow_anyone,
        authorized_keys: args.authorized_keys,
    };
    let listeners = Listeners::open(&endpoints, &door, &engine).await?;
    // Held until shutdown; dropping it withdraws the announcement.
    let _announcement = match args.announce {
        Some(name) => Some(announce(name, &listeners)?),
        None => None,
    };
    set_up(&engine, args.location, args.device).await?;

    let stopped = until_stopped(&engine).await;
    info!("shutting down");
    listeners.close().await;
    stopped
}

/// Announces the engine by mDNS, under `name` or else the machine's.
fn announce(name: Option<String>, listeners: &Listeners) -> Result<Announcement> {
    if listeners.quic_ports.is_empty() {
        return Err(anyhow!(
            "--announce needs a QUIC listener: add --listen quic:0.0.0.0:7373"
        ));
    }
    let name = name.unwrap_or_else(announcement::hostname);
    let key = listeners.identity.as_ref().map(Identity::public_key);
    let announcement = Announcement::start(&name, &listeners.quic_ports, key)?;
    info!(name, ports = ?listeners.quic_ports, "announced by mDNS");
    if !listeners.reachable_from_outside {
        warn!("announced, but only listening on this machine: others will not get through");
    }
    Ok(announcement)
}

/// Gives the engine what the command line asked for: a place, a receiver.
async fn set_up(
    engine: &Engine,
    location: Option<Location>,
    device: Option<DeviceArgs>,
) -> Result<()> {
    let handle = engine.handle();
    if let Some(location) = location {
        handle
            .command(Command::SetLocation(Some(location)))
            .await?
            .map_err(|reason| anyhow!("could not set the location: {reason}"))?;
        info!(%location, "receiver location set");
    }
    if let Some(device) = device {
        for cmd in [Command::OpenDevice(device.clone()), Command::StartStream] {
            handle
                .command(cmd)
                .await?
                .map_err(|reason| anyhow!("could not start device '{device}': {reason}"))?;
        }
        info!(%device, "device started");
    }
    Ok(())
}

/// Waits to be told to stop, or for the engine to fail.
async fn until_stopped(engine: &Engine) -> Result<()> {
    let mut terminate = signal(SignalKind::terminate())?;
    tokio::select! {
        result = tokio::signal::ctrl_c() => Ok(result?),
        _ = terminate.recv() => Ok(()),
        // Without its controller the engine serves nobody: better gone,
        // and started again by whatever looks after it.
        _ = async {
            while engine.is_running() {
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        } => Err(anyhow!("the engine's controller thread failed")),
    }
}
