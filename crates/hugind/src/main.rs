//! The Hugin engine daemon.

use anyhow::{Context, Result, anyhow};
use clap::Parser;
use hugin_dev_sim::SimDriver;
use hugin_device::Driver;
use hugin_engine::{Engine, bind_unix, serve_tcp, serve_unix};
use hugin_proto::{Command, Endpoint};
use hugin_types::DeviceArgs;
use std::path::PathBuf;
use tokio::net::TcpListener;
use tokio::signal::unix::{SignalKind, signal};
use tracing::info;

#[derive(Debug, Parser)]
#[command(version, about = "Hugin SDR engine daemon")]
struct Args {
    /// Where to listen: unix:PATH or tcp:HOST:PORT. May be given several
    /// times. Defaults to the per-user Unix socket. TCP has no encryption or
    /// authentication; bind it to localhost or a VPN interface.
    #[arg(long, value_name = "ENDPOINT")]
    listen: Vec<Endpoint>,

    /// Receiver to open and start at launch: DRIVER or
    /// DRIVER,KEY=VALUE,... (for example "sim", "sim,rate=192000" or "airspyhf").
    /// Without it the engine waits for a client to open a device.
    #[arg(long, value_name = "DEVICE")]
    device: Option<DeviceArgs>,
}

/// The receiver backends built into this daemon.
fn drivers() -> Vec<Box<dyn Driver>> {
    let mut drivers: Vec<Box<dyn Driver>> = vec![Box::new(SimDriver)];
    #[cfg(feature = "airspyhf")]
    drivers.push(Box::new(hugin_dev_airspyhf::AirspyHfDriver));
    drivers
}

fn main() -> Result<()> {
    let args = Args::parse();
    tracing_subscriber::fmt()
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
                tokio::spawn(serve_tcp(listener, engine.handle()));
            }
        }
        info!(%endpoint, "listening");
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
    tokio::select! {
        result = tokio::signal::ctrl_c() => result?,
        _ = terminate.recv() => {}
    }
    info!("shutting down");

    for path in socket_files {
        let _ = std::fs::remove_file(path);
    }
    Ok(())
}
