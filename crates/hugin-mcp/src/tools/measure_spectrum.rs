use crate::context::Context;
use crate::json::rounded;
use crate::measure::spectrum_stats::SpectrumStats;
use hugin_proto::{MediaHeader, SpectrumFrame, SpectrumSource, StreamSpec, Traces};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

pub const DESCRIPTION: &str = "Measures the spectrum an engine's receiver sees, over some \
seconds: the noise floor per bin, the strongest signals with frequency, level in dBFS and \
level over the noise, and the level at any frequencies asked about (`at_hz`). Also how many \
spectrum frames arrived against how many were asked for, and gaps. By default over the whole \
band of the receiver; `f_lo`/`f_hi` zoom in, which also sharpens the frequencies reported. \
`trace_points` adds the spectrum itself, reduced to that many points. Needs a started receiver; one in standby is woken.";

/// Frames per second asked of the engine.
const FPS: u8 = 20;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Args {
    /// Engine name or endpoint. May be left out when only one engine is known.
    pub engine: Option<String>,
    /// How long to measure; 1 second if left out.
    pub seconds: Option<f64>,
    /// Lower edge in Hz; the lower edge of the receiver's band if left out.
    pub f_lo: Option<f64>,
    /// Upper edge in Hz; the upper edge of the receiver's band if left out.
    pub f_hi: Option<f64>,
    /// Frequency bins across the range, 16 to 4096; 2048 if left out.
    pub bins: Option<u16>,
    /// How many of the strongest signals to report; 10 if left out.
    pub peaks: Option<usize>,
    /// How far over the noise floor a signal must be to count, in dB; 10
    /// if left out.
    pub min_snr_db: Option<f32>,
    /// Frequencies in Hz whose level to report.
    #[serde(default)]
    pub at_hz: Vec<f64>,
    /// Include the spectrum itself, reduced to at most this many points.
    pub trace_points: Option<usize>,
}

/// The levels of one trace of a frame, in dBFS.
fn levels(frame: &SpectrumFrame, trace: usize) -> Vec<Option<f32>> {
    frame
        .trace(trace)
        .iter()
        .map(|&value| SpectrumFrame::dequantize(value))
        .collect()
}

pub async fn run(context: &Context, args: Args) -> Result<Value, String> {
    let (name, link) = context.link(args.engine.as_deref()).await?;
    let duration = super::seconds(args.seconds.unwrap_or(1.0))?;
    let (state, _) = link.state().await?;
    let device = state
        .device
        .as_ref()
        // One in standby starts when its spectrum is asked for.
        .filter(|device| device.stream.is_wanted())
        .ok_or("no receiver is started on this engine")?;
    let f_lo = args
        .f_lo
        .unwrap_or(device.center_hz - device.sample_rate / 2.0);
    let f_hi = args
        .f_hi
        .unwrap_or(device.center_hz + device.sample_rate / 2.0);
    if f_hi.partial_cmp(&f_lo) != Some(std::cmp::Ordering::Greater) {
        return Err(format!("f_hi ({f_hi}) must be above f_lo ({f_lo})"));
    }
    let bins = args.bins.unwrap_or(2048).clamp(16, 4096);

    let spec = StreamSpec::Spectrum {
        source: SpectrumSource::Wideband,
        f_lo,
        f_hi,
        bins,
        max_fps: FPS,
        traces: Traces {
            max: true,
            avg: true,
            min: false,
        },
    };
    let mut subscription = link.subscribe(spec).await?;
    let mut stats = SpectrumStats::new(f_lo, f_hi, bins as usize);
    let mut discontinuities = 0;
    let deadline = tokio::time::Instant::now() + duration;
    while let Ok(media) = tokio::time::timeout_at(deadline, subscription.next()).await {
        let Some(media) = media else {
            return Err("the connection to the engine was lost".into());
        };
        if media.header.flags & MediaHeader::FLAG_DISCONTINUITY != 0 {
            discontinuities += 1;
        }
        let frame = SpectrumFrame::decode(media.payload).map_err(|err| err.to_string())?;
        if frame.bins as usize != stats.bins() {
            continue;
        }
        stats.add(&levels(&frame, 0), &levels(&frame, 1));
    }
    drop(subscription);
    if stats.frames() == 0 {
        return Err("no spectrum frames arrived; is the receiver delivering samples?".into());
    }

    let bin_hz = (f_hi - f_lo) / bins as f64;
    let floor = stats.noise_floor_db();
    let peaks: Vec<Value> = stats
        .peaks(args.peaks.unwrap_or(10), args.min_snr_db.unwrap_or(10.0))
        .iter()
        .map(|peak| {
            json!({
                "freq_hz": rounded(peak.freq_hz, 0),
                "dbfs": rounded(peak.dbfs as f64, 1),
                "snr_db": rounded(peak.snr_db as f64, 1),
            })
        })
        .collect();
    let at: Vec<Value> = args
        .at_hz
        .iter()
        .map(|&freq| {
            let level = stats.level_at(freq);
            json!({
                "freq_hz": freq,
                "dbfs": level.map(|db| rounded(db as f64, 1)),
                "snr_db": level.zip(floor).map(|(db, floor)| rounded((db - floor) as f64, 1)),
            })
        })
        .collect();

    let mut out = json!({
        "engine": name,
        "f_lo": f_lo,
        "f_hi": f_hi,
        "bin_hz": rounded(bin_hz, 2),
        "note": "levels are the strongest seen in a bin over the time measured, in dBFS as \
                 the engine's spectrum scales them: right for noise per bin, about 2 dB low \
                 for a steady tone. Frequencies are bin centres, good to half a bin",
        "noise_floor_dbfs": floor.map(|db| rounded(db as f64, 1)),
        "peaks": peaks,
        "at": at,
        "frames": stats.frames(),
        "frames_per_s": rounded(stats.frames() as f64 / duration.as_secs_f64(), 1),
        "frames_per_s_asked": FPS.min(state.spectrum.rows_per_s.ceil() as u8),
        "discontinuities": discontinuities,
    });
    if let Some(points) = args.trace_points {
        let trace: Vec<Value> = stats
            .trace(points.clamp(1, 4096))
            .into_iter()
            .map(|(freq, level)| json!([rounded(freq, 0), level.map(|db| rounded(db as f64, 1))]))
            .collect();
        out["trace_hz_dbfs"] = Value::Array(trace);
    }
    Ok(out)
}
