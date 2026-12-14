//! `hugin-ctl bandplan`: what the band plan files say, without an engine.

use anyhow::{Context, Result, bail};
use clap::Subcommand;
use hugin_bandplan::{BUILTIN, Plan, PlanFile, Station, config_dir};
use std::path::PathBuf;

#[derive(Debug, Subcommand)]
pub enum BandplanAction {
    /// What is known at a frequency in Hz: its band, the segment of it,
    /// and the stations nearby.
    At {
        hz: f64,
        /// How far off a station may be and still be listed, in Hz.
        #[arg(long, default_value_t = 3000.0)]
        within: f64,
    },
    /// List the bands and stations of the plan, or of a part of it.
    List {
        /// Lower edge in Hz.
        #[arg(long, default_value_t = 0.0)]
        lo: f64,
        /// Upper edge in Hz.
        #[arg(long, default_value_t = f64::MAX)]
        hi: f64,
    },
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
    match action {
        BandplanAction::At { hz, within } => {
            let plan = load(region);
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
            for station in plan.stations_in(hz - within, hz + within) {
                println!("{}", station_line(station));
            }
        }
        BandplanAction::List { lo, hi } => {
            let plan = load(region);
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
            for station in plan.stations_in(lo, hi) {
                println!("{}", station_line(station));
            }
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
fn load(region: u8) -> Plan {
    let (plan, problems) = Plan::load(region, &config_dir());
    for problem in problems {
        eprintln!("hugin-ctl: band plan: {problem}");
    }
    plan
}
