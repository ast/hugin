//! The Hugin engine daemon.

mod announcement;

use announcement::Announcement;
use anyhow::{Context, Result, anyhow};
use clap::Parser;
use hugin_dev_sim::SimDriver;
use hugin_device::Driver;
use hugin_engine::{Engine, bind_unix, serve_tcp, serve_unix};
use hugin_proto::{Command, Endpoint};
use hugin_types::{DeviceArgs, Location};
use std::path::PathBuf;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::signal::unix::{SignalKind, signal};
use tracing::{info, warn};

#[derive(Debug, Parser)]
#[command(version, about = "Hugin SDR engine daemon")]
struct Args {
    /// Where to listen: unix:PATH or tcp:HOST:PORT. May be given several
    /// times. Defaults to the per-user Unix socket. TCP has no encryption or
    /// authentication; bind it to localhost or a VPN interface.
    #[arg(long, value_name = "ENDPOINT")]
    listen: Vec<Endpoint>,

    /// Receiver to open and start at launch: DRIVER or
    /// DRIVER,KEY=VALUE,... (for example "sim", "sim,rate=192000", "airspyhf", or
    /// "airspy,lo=125000000" for an Airspy behind a 125 MHz up-converter).
    /// Without it the engine waits for a client to open a device.
    #[arg(long, value_name = "DEVICE")]
    device: Option<DeviceArgs>,

    /// Announce the engine on the local network by mDNS, under NAME or
    /// else this machine's name, so that clients can find it. Needs a TCP
    /// listener. Remember that anyone who can reach that port controls
    /// the engine.
    #[arg(long, value_name = "NAME", num_args = 0..=1)]
    announce: Option<Option<String>>,

    /// Where the receiver's antenna is: LATITUDE,LONGITUDE in degrees
    /// (57.71,11.97; south and west negative) or a Maidenhead locator
    /// (JO57xr). Clients use it for what depends on the place, such as
    /// whether it is day there and which bands are likely open.
    #[arg(long, value_name = "PLACE", allow_hyphen_values = true)]
    location: Option<Location>,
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

    // The runtime only moves bytes; DSP runs on the engine's own threads.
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

    let engine = Engine::start(drivers(), hugin_plugins::registry());
    let mut socket_files: Vec<PathBuf> = Vec::new();
    let mut tcp_ports: Vec<u16> = Vec::new();
    let mut reachable_from_outside = false;
    for endpoint in &endpoints {
        match endpoint {
            Endpoint::Unix(path) => {
                let listener =
                    bind_unix(path).with_context(|| format!("could not listen on {endpoint}"))?;
                socket_files.push(path.clone());
                tokio::spawn(serve_unix(listener, engine.handle()));
            }
            Endpoint::Tcp(addr) => {
                let listener = TcpListener::bind(addr.as_str())
                    .await
                    .with_context(|| format!("could not listen on {endpoint}"))?;
                let local = listener.local_addr()?;
                tcp_ports.push(local.port());
                reachable_from_outside |= !local.ip().is_loopback();
                tokio::spawn(serve_tcp(listener, engine.handle()));
            }
        }
        info!(%endpoint, "listening");
    }

    // Held until shutdown; dropping it withdraws the announcement.
    let _announcement = match args.announce {
        None => None,
        Some(_) if tcp_ports.is_empty() => {
            return Err(anyhow!(
                "--announce needs a TCP listener: add --listen tcp:HOST:PORT"
            ));
        }
        Some(name) => {
            let name = name.unwrap_or_else(announcement::hostname);
            let announcement = Announcement::start(&name, &tcp_ports)?;
            info!(name, ports = ?tcp_ports, "announced by mDNS");
            if !reachable_from_outside {
                warn!("announced, but only listening on this machine: others will not get through");
            }
            Some(announcement)
        }
    };

    if let Some(location) = args.location {
        engine
            .handle()
            .command(Command::SetLocation(Some(location)))
            .await?
            .map_err(|reason| anyhow!("could not set the location: {reason}"))?;
        info!(%location, "receiver location set");
    }

    if let Some(device) = args.device {
        let handle = engine.handle();
        for cmd in [Command::OpenDevice(device.clone()), Command::StartStream] {
            handle
                .command(cmd)
                .await?
                .map_err(|reason| anyhow!("could not start device '{device}': {reason}"))?;
        }
        info!(%device, "device started");
    }

    let mut terminate = signal(SignalKind::terminate())?;
    let mut failed = false;
    tokio::select! {
        result = tokio::signal::ctrl_c() => result?,
        _ = terminate.recv() => {}
        // Without its controller the engine serves nobody: better gone,
        // and started again by whatever looks after it.
        _ = async {
            while engine.is_running() {
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        } => failed = true,
    }
    info!("shutting down");

    for path in socket_files {
        let _ = std::fs::remove_file(path);
    }
    if failed {
        return Err(anyhow!("the engine's controller thread failed"));
    }
    Ok(())
}
