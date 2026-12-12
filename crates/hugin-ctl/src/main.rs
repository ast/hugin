//! Command-line client for the Hugin engine: debugging, scripting and tests.

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use hugin_client::{Client, ServerEvent};
use hugin_proto::{
    ClientMsg, Command, Endpoint, MediaKind, ServerMsg, SpectrumConfig, SpectrumFrame,
    SpectrumSource, StreamSpec, Traces,
};
use hugin_types::DeviceArgs;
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
    /// Set the FFT size of the wideband spectrum.
    SetFft { size: u32 },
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
        Action::SetFft { size } => {
            let config = SpectrumConfig {
                fft_size: size,
                ..welcome.snapshot.spectrum
            };
            run_command(&mut client, Command::SetSpectrum(config)).await?;
        }
        Action::Open { device } => run_command(&mut client, Command::OpenDevice(device)).await?,
        Action::Close => run_command(&mut client, Command::CloseDevice).await?,
        Action::Start => run_command(&mut client, Command::StartStream).await?,
        Action::Stop => run_command(&mut client, Command::StopStream).await?,
        Action::Center { hz } => run_command(&mut client, Command::SetCenter(hz)).await?,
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
