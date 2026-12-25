//! The Hugin engine daemon.

mod announcement;

use announcement::Announcement;
use anyhow::{Context, Result, anyhow};
use clap::Parser;
use hugin_dev_sim::SimDriver;
use hugin_device::Driver;
use hugin_engine::{Engine, bind_unix, serve_quic, serve_unix};
use hugin_net::{Admission, AuthorizedKeys, Identity, QuicListener};
use hugin_proto::{Command, Endpoint};
use hugin_types::{DeviceArgs, Location};
use std::path::PathBuf;
use std::sync::Arc;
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
    let mut quic_ports: Vec<u16> = Vec::new();
    let mut quic_closers = Vec::new();
    // Who this engine is to clients on other machines. Made when first
    // needed, and then kept: clients remember it.
    let mut identity: Option<Identity> = None;
    let mut reachable_from_outside = false;
    // Whom the network listeners let in. Read when first needed.
    let mut admission: Option<Arc<Admission>> = None;
    for endpoint in &endpoints {
        match endpoint {
            Endpoint::Unix(path) => {
                let listener =
                    bind_unix(path).with_context(|| format!("could not listen on {endpoint}"))?;
                socket_files.push(path.clone());
                tokio::spawn(serve_unix(listener, engine.handle()));
            }
            Endpoint::Quic(addr) => {
                let identity = match &identity {
                    Some(identity) => identity,
                    None => {
                        let path = identity_path();
                        let loaded = Identity::load_or_create(&path)?;
                        info!(
                            key = %loaded.public_key().fingerprint(),
                            file = %path.display(),
                            "this engine's key"
                        );
                        identity.insert(loaded)
                    }
                };
                let bind = tokio::net::lookup_host(addr.as_str())
                    .await
                    .with_context(|| format!("could not listen on {endpoint}"))?
                    .next()
                    .with_context(|| format!("{endpoint} is no address of this machine"))?;
                let listener = QuicListener::bind(bind, identity)?;
                let local = listener.local_addr();
                quic_ports.push(local.port());
                quic_closers.push(listener.closer());
                reachable_from_outside |= !local.ip().is_loopback();
                let admission = match &admission {
                    Some(admission) => admission,
                    None if args.allow_anyone => {
                        warn!("--allow-anyone: whoever reaches the port controls this engine");
                        admission.insert(Arc::new(Admission::Anyone))
                    }
                    None => {
                        let path = args
                            .authorized_keys
                            .clone()
                            .or_else(AuthorizedKeys::default_path)
                            .context(
                                "no home directory to look for authorized_keys in: \
                                 say who is let in with --authorized-keys FILE",
                            )?;
                        let keys = AuthorizedKeys::load(&path)?;
                        info!(file = %path.display(), "clients are let in by the keys in this file");
                        admission.insert(Arc::new(Admission::Listed(keys)))
                    }
                };
                tokio::spawn(serve_quic(listener, engine.handle(), Arc::clone(admission)));
            }
        }
        info!(%endpoint, "listening");
    }

    // Held until shutdown; dropping it withdraws the announcement.
    let _announcement = match args.announce {
        None => None,
        Some(_) if quic_ports.is_empty() => {
            return Err(anyhow!(
                "--announce needs a QUIC listener: add --listen quic:0.0.0.0:7373"
            ));
        }
        Some(name) => {
            let name = name.unwrap_or_else(announcement::hostname);
            let key = identity.as_ref().map(Identity::public_key);
            let announcement = Announcement::start(&name, &quic_ports, key)?;
            info!(name, ports = ?quic_ports, "announced by mDNS");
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
    // Clients on other machines are told, so that they know at once and
    // can begin to look for the engine again.
    for closer in &quic_closers {
        closer.close("the engine is shutting down").await;
    }

    for path in socket_files {
        let _ = std::fs::remove_file(path);
    }
    if failed {
        return Err(anyhow!("the engine's controller thread failed"));
    }
    Ok(())
}

/// Where the engine's key is kept: the service's state directory when
/// systemd gives one, else the user's own.
fn identity_path() -> PathBuf {
    std::env::var_os("STATE_DIRECTORY")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join("identity.key"))
        .unwrap_or_else(Identity::default_path)
}
