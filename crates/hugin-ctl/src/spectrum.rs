//! `hugin-ctl set-spectrum` and `hugin-ctl spectrum`: how the wideband
//! spectrum is computed, and what it shows.

use crate::engine::Engine;
use anyhow::{Context, Result, bail};
use clap::Args;
use hugin_proto::{
    Command, MediaKind, SpectrumConfig, SpectrumFrame, SpectrumSource, StreamSpec, Traces,
    WindowKind,
};

#[derive(Debug, Args)]
pub struct SetSpectrumArgs {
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
}

#[derive(Debug, Clone, Copy, clap::ValueEnum)]
enum WindowArg {
    Hann,
    Hamming,
    BlackmanHarris,
}

#[derive(Debug, Args)]
pub struct SpectrumArgs {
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
}

/// Changes the settings given and leaves the rest.
pub async fn set(engine: &mut Engine, args: SetSpectrumArgs) -> Result<()> {
    let current = engine.welcome.snapshot.spectrum;
    let config = SpectrumConfig {
        fft_size: args.fft_size.unwrap_or(current.fft_size),
        rows_per_s: args.rate.unwrap_or(current.rows_per_s),
        window: args.window.map_or(current.window, |window| match window {
            WindowArg::Hann => WindowKind::Hann,
            WindowArg::Hamming => WindowKind::Hamming,
            WindowArg::BlackmanHarris => WindowKind::BlackmanHarris,
        }),
    };
    engine.command(Command::SetSpectrum(config)).await?;
    println!("{config:?}");
    Ok(())
}

/// Prints the highest level seen in each bin, as CSV.
pub async fn print(engine: &mut Engine, args: SpectrumArgs) -> Result<()> {
    let device = engine
        .welcome
        .snapshot
        .device
        .as_ref()
        .context("no device is open")?;
    // One in standby starts when its spectrum is asked for.
    if !device.stream.is_wanted() {
        bail!("the device is stopped; run `hugin-ctl start` first");
    }
    let f_lo = args
        .lo
        .unwrap_or(device.center_hz - device.sample_rate / 2.0);
    let f_hi = args
        .hi
        .unwrap_or(device.center_hz + device.sample_rate / 2.0);
    let peaks = collect(engine, f_lo, f_hi, &args).await?;

    println!("freq_hz,max_dbfs");
    let bin_width = (f_hi - f_lo) / args.bins as f64;
    for (bin, peak) in peaks.iter().enumerate() {
        let freq = f_lo + (bin as f64 + 0.5) * bin_width;
        match SpectrumFrame::dequantize(*peak) {
            Some(db) => println!("{freq:.1},{db:.1}"),
            None => println!("{freq:.1},"),
        }
    }
    Ok(())
}

/// Subscribes to the spectrum and returns the highest level seen per bin
/// over the frames asked for, as quantised levels.
async fn collect(
    engine: &mut Engine,
    f_lo: f64,
    f_hi: f64,
    args: &SpectrumArgs,
) -> Result<Vec<u8>> {
    const SUB: u32 = 1;
    let spec = StreamSpec::Spectrum {
        source: SpectrumSource::Wideband,
        f_lo,
        f_hi,
        bins: args.bins,
        max_fps: args.fps,
        traces: Traces::MAX,
    };
    engine.subscribe(SUB, spec).await?;

    let mut peaks = vec![SpectrumFrame::NO_DATA; args.bins as usize];
    for _ in 0..args.frames {
        let (_, payload) = engine
            .next_media(
                SUB,
                MediaKind::Spectrum,
                "no spectrum arrived within 5 seconds",
            )
            .await?;
        let frame = SpectrumFrame::decode(payload)?;
        for (peak, &level) in peaks.iter_mut().zip(frame.trace(0)) {
            *peak = (*peak).max(level);
        }
    }
    Ok(peaks)
}
