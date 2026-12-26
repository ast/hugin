//! `hugin-ctl listen` and `hugin-ctl audio`: a channel's audio, through
//! the sound card or into a file.

use crate::engine::Engine;
use anyhow::{Context, Result, bail};
use clap::Args;
use hugin_client::{AudioOutput, Player, write_wav};
use hugin_proto::{AUDIO_SAMPLE_RATE, AudioCodec, MediaKind, StreamSpec};
use hugin_types::ChannelId;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const SUB: u32 = 1;
const SILENT: &str =
    "no audio arrived within 5 seconds; is the receiver streaming and the channel in its band?";
/// Bytes of 16-bit PCM in a second of audio.
const BYTES_PER_S: f64 = (AUDIO_SAMPLE_RATE * 2) as f64;

#[derive(Debug, Args)]
pub struct ListenArgs {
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
}

#[derive(Debug, Args)]
pub struct RecordArgs {
    /// Channel id, as printed by `channel add` and `channel list`.
    channel: u32,
    /// Where to write the recording.
    #[arg(long, value_name = "FILE")]
    wav: PathBuf,
    #[arg(long, default_value_t = 5.0)]
    seconds: f64,
}

/// Plays a channel through the sound card, for the time asked or until
/// the connection ends, and reports how playback went.
pub async fn listen(engine: &mut Engine, args: ListenArgs) -> Result<()> {
    let codec = args
        .opus
        .map_or(AudioCodec::Pcm16, |bitrate| AudioCodec::Opus { bitrate });
    let output = AudioOutput::open().map_err(anyhow::Error::msg)?;
    let sink = output.sink();
    sink.set_volume(args.volume);
    let mut player = Player::new(codec, sink.clone()).map_err(anyhow::Error::msg)?;
    let channel = ChannelId(args.channel);
    engine
        .subscribe(SUB, StreamSpec::Audio { channel, codec })
        .await?;

    let deadline = args
        .seconds
        .map(|s| Instant::now() + Duration::from_secs_f64(s.max(0.0)));
    let mut packets = 0u64;
    // The level of the signal, as the engine told it last.
    let mut level = None;
    while deadline.is_none_or(|deadline| Instant::now() < deadline) {
        let (header, payload) = engine.next_media(SUB, MediaKind::Audio, SILENT).await?;
        level = header.level_dbfs().or(level);
        player.packet(&header, &payload);
        packets += 1;
    }
    let (underruns, overflows) = sink.glitches();
    println!(
        "played {packets} packets; sound card asked {} times; {underruns} underruns, {overflows} overflows",
        sink.callbacks()
    );
    println!(
        "{} packets lost on the way and filled in, {} came too late; \
         arrival uneven by {:.1} ms, {} ms kept in hand",
        player.timeline().concealed(),
        player.timeline().late(),
        player.meter().jitter_ms(),
        player.cushion_ms()
    );
    if let Some(dbfs) = level {
        println!("signal level {dbfs:.1} dBFS");
    }
    if let Some(error) = sink.error() {
        bail!("the sound card reported: {error}");
    }
    Ok(())
}

/// Records a channel to a WAV file (48 kHz, 16-bit, mono).
pub async fn record(engine: &mut Engine, args: RecordArgs) -> Result<()> {
    let samples = collect(engine, ChannelId(args.channel), args.seconds).await?;
    write_wav(&args.wav, &samples)
        .with_context(|| format!("could not write {}", args.wav.display()))?;
    println!(
        "wrote {:.1} s of audio to {}",
        samples.len() as f64 / BYTES_PER_S,
        args.wav.display()
    );
    Ok(())
}

/// Collects `seconds` of a channel's audio as 16-bit PCM bytes.
async fn collect(engine: &mut Engine, channel: ChannelId, seconds: f64) -> Result<Vec<u8>> {
    let codec = AudioCodec::Pcm16;
    engine
        .subscribe(SUB, StreamSpec::Audio { channel, codec })
        .await?;

    let wanted = (seconds.max(0.0) * BYTES_PER_S) as usize;
    let mut pcm = Vec::with_capacity(wanted);
    while pcm.len() < wanted {
        let (_, payload) = engine.next_media(SUB, MediaKind::Audio, SILENT).await?;
        pcm.extend_from_slice(&payload);
    }
    pcm.truncate(wanted & !1);
    Ok(pcm)
}
