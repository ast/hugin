//! `hugin-ctl bandplan`: what the band plan files say, without an engine.

use anyhow::{Context, Result, bail};
use clap::Subcommand;
use hugin_bandplan::{
    BUILTIN, Band, Kind, Plan, PlanFile, Station, UtcTime, cache_dir, config_dir,
};
use std::path::PathBuf;

#[derive(Debug, Subcommand)]
pub enum BandplanAction {
    /// What is known at a frequency in Hz: its band, the segment of it,
    /// and the stations nearby that are on the air now.
    At {
        hz: f64,
        /// How far off a station may be and still be listed, in Hz.
        #[arg(long, default_value_t = 3000.0)]
        within: f64,
        /// List the stations that are not on the air now as well.
        #[arg(long)]
        all: bool,
    },
    /// List the bands of the plan and the stations on the air now, or
    /// those of a part of it.
    List {
        /// Lower edge in Hz.
        #[arg(long, default_value_t = 0.0)]
        lo: f64,
        /// Upper edge in Hz.
        #[arg(long, default_value_t = f64::MAX)]
        hi: f64,
        /// List the stations that are not on the air now as well.
        #[arg(long)]
        all: bool,
    },
    /// Turn a band plan file of SDR++ (its `bandplans/*.json`) into one of
    /// Hugin's, printed for putting in ~/.config/hugin/bandplan.d/.
    ImportSdrpp { file: PathBuf },
    /// Write the files that come with the program into a directory, as a
    /// start for one's own. A file put in ~/.config/hugin/bandplan.d/
    /// under the same name takes the place of the one that came with the
    /// program; under another name it adds to them.
    Export { dir: PathBuf },
    /// Read a band plan file and say what is wrong with it, if anything.
    Check { file: PathBuf },
}

fn mhz(hz: f64) -> String {
    format!("{:.6} MHz", hz / 1e6)
}

fn station_line(station: &Station) -> String {
    let mut line = format!("{:>14}  {}", mhz(station.freq_hz), station.name);
    if let Some(mode) = &station.mode {
        line.push_str(&format!("  {mode}"));
    }
    line.push_str(&format!("  ({})", station.kind.name()));
    if !station.note.is_empty() {
        line.push_str(&format!("  {}", station.note));
    }
    line
}

pub fn run(region: u8, action: BandplanAction) -> Result<()> {
    // One moment for the whole answer.
    let now = UtcTime::now();
    match action {
        BandplanAction::At { hz, within, all } => {
            let plan = load(region, now);
            match plan.band_at(hz) {
                Some(band) => println!(
                    "band: {} ({}), {} to {}",
                    band.name,
                    band.kind.name(),
                    mhz(band.lo_hz),
                    mhz(band.hi_hz)
                ),
                None => println!("band: none"),
            }
            if let Some(segment) = plan.segment_at(hz) {
                let mode = segment.mode.as_deref().unwrap_or("any mode");
                println!(
                    "segment: {} ({mode}), {} to {}",
                    segment.name,
                    mhz(segment.lo_hz),
                    mhz(segment.hi_hz)
                );
            }
            stations(&plan, hz - within, hz + within, all, now);
        }
        BandplanAction::ImportSdrpp { file } => print!("{}", import_sdrpp(&file)?.to_toml()),
        BandplanAction::List { lo, hi, all } => {
            let plan = load(region, now);
            for band in plan.bands_in(lo, hi) {
                println!(
                    "{:>14} to {:>14}  {}  ({})",
                    mhz(band.lo_hz),
                    mhz(band.hi_hz),
                    band.name,
                    band.kind.name()
                );
                for segment in &band.segments {
                    println!(
                        "{:>14} to {:>14}    {}",
                        mhz(segment.lo_hz),
                        mhz(segment.hi_hz),
                        segment.name
                    );
                }
            }
            stations(&plan, lo, hi, all, now);
        }
        BandplanAction::Export { dir } => {
            std::fs::create_dir_all(&dir)
                .with_context(|| format!("cannot create {}", dir.display()))?;
            for (name, text) in BUILTIN {
                let path = dir.join(name);
                if path.exists() {
                    println!("{} is there already: left as it is", path.display());
                    continue;
                }
                std::fs::write(&path, text)
                    .with_context(|| format!("cannot write {}", path.display()))?;
                println!("{}", path.display());
            }
        }
        BandplanAction::Check { file } => {
            let text = std::fs::read_to_string(&file)
                .with_context(|| format!("cannot read {}", file.display()))?;
            let plan = match PlanFile::parse(&text) {
                Ok(plan) => plan,
                Err(err) => bail!("{}: {err}", file.display()),
            };
            let problems = plan.problems();
            for problem in &problems {
                println!("{problem}");
            }
            if !problems.is_empty() {
                bail!("{} has {} problems", file.display(), problems.len());
            }
            println!(
                "{}: {} bands, {} stations, for {}",
                file.display(),
                plan.bands.len(),
                plan.stations.len(),
                plan.region
                    .map_or("every region".to_string(), |r| format!("region {r}"))
            );
        }
    }
    Ok(())
}

/// The plan as the programs use it, with what is wrong with the files
/// said on the way.
pub fn load(region: u8, now: UtcTime) -> Plan {
    let (plan, problems) = Plan::load(region, &config_dir(), &cache_dir(), now);
    for problem in problems {
        eprintln!("hugin-ctl: band plan: {problem}");
    }
    plan
}

/// Prints the stations in a range: those on the air now, or all that are
/// known, each with its schedule.
fn stations(plan: &Plan, lo_hz: f64, hi_hz: f64, all: bool, now: UtcTime) {
    if all {
        for station in plan.stations_in(lo_hz, hi_hz) {
            println!("{}", station_line(station));
        }
        return;
    }
    let on_air = plan.on_air(lo_hz, hi_hz, now);
    for station in &on_air {
        println!("{}", station_line(station));
    }
    let silent = plan
        .stations_in(lo_hz, hi_hz)
        .iter()
        .filter(|station| !station.on_air(now))
        .count();
    if silent > 0 {
        println!("({silent} more are not on the air now: --all lists them)");
    }
}

/// The bands of an SDR++ band plan file.
fn import_sdrpp(file: &PathBuf) -> Result<PlanFile> {
    let text =
        std::fs::read_to_string(file).with_context(|| format!("cannot read {}", file.display()))?;
    let json: serde_json::Value =
        serde_json::from_str(&text).with_context(|| format!("{} is not JSON", file.display()))?;
    let Some(bands) = json["bands"].as_array() else {
        bail!(
            "{} has no \"bands\": not an SDR++ band plan",
            file.display()
        );
    };
    let mut plan = PlanFile {
        name: json["name"]
            .as_str()
            .unwrap_or("Imported from SDR++")
            .to_string(),
        ..PlanFile::default()
    };
    for band in bands {
        let (Some(lo_hz), Some(hi_hz)) = (band["start"].as_f64(), band["end"].as_f64()) else {
            continue;
        };
        let kind = match band["type"].as_str().unwrap_or("") {
            "amateur" => Kind::Amateur,
            "broadcast" => Kind::Broadcast,
            "aviation" => Kind::Aero,
            "marine" => Kind::Marine,
            "military" | "satellite" => Kind::Utility,
            _ => Kind::Other,
        };
        plan.bands.push(Band {
            name: band["name"].as_str().unwrap_or("").to_string(),
            lo_hz,
            hi_hz,
            kind,
            segments: Vec::new(),
        });
    }
    plan.bands.sort_by(|a, b| a.lo_hz.total_cmp(&b.lo_hz));
    Ok(plan.sound())
}
