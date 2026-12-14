//! `hugin-ctl data`: fetching what Hugin knows from elsewhere.

use anyhow::{Result, anyhow};
use clap::Subcommand;
use hugin_bandplan::{UtcTime, cache_dir};
use hugin_data::{EibiCache, SigidCache, SwpcCache};
use std::io::Write;

#[derive(Debug, Subcommand)]
pub enum DataAction {
    /// Fetch the EiBi broadcast schedules of the season (from
    /// www.eibispace.de, free to use) if those at hand are missing or more
    /// than a week old, and the space weather (from NOAA, public domain)
    /// if it is more than half an hour old. The requests say nothing of
    /// the user.
    Update {
        /// Ask the servers even if what is at hand is recent.
        #[arg(long)]
        force: bool,
    },
    /// Fetch the catalogue of known kinds of signal from the Signal
    /// Identification Guide (sigidwiki.com), which `hugin-ctl identify`
    /// and the client's "identify" match against. Only ever fetched when
    /// asked for, here or in the client: the facts of each kind (name,
    /// frequencies, width, modulation, where its page is), a page at a
    /// time with ten seconds between, as the wiki asks of robots. It is
    /// kept on this machine and good for a month.
    Signals {
        /// Fetch it even if the one at hand is recent.
        #[arg(long)]
        force: bool,
    },
    /// Say what has been fetched and where it is kept.
    Status,
}

pub fn run(action: DataAction) -> Result<()> {
    let cache = EibiCache::new(&cache_dir(), UtcTime::now());
    let weather = SwpcCache::new(&cache_dir());
    match action {
        DataAction::Update { force } => {
            // Each is tried, whatever becomes of the other.
            let schedules = if !force && cache.is_fresh() {
                println!("{} is less than a week old", cache.path().display());
                Ok(())
            } else {
                cache.update().map(|fetched| {
                    println!(
                        "{}: {} transmissions, {}",
                        fetched.path.display(),
                        fetched.stations,
                        if fetched.changed {
                            "fetched"
                        } else {
                            "unchanged on the server"
                        }
                    );
                })
            };
            let space = if !force && weather.is_fresh() {
                println!("the space weather is less than half an hour old");
                Ok(())
            } else {
                weather
                    .update()
                    .map(|now| println!("space weather: {}", now.summary()))
            };
            schedules.and(space).map_err(|reason| anyhow!(reason))?;
        }
        DataAction::Signals { force } => {
            let catalog = SigidCache::new(&cache_dir());
            if !force && catalog.is_fresh() {
                println!("{} is less than a month old", catalog.path().display());
                return Ok(());
            }
            println!("fetching from {}, ten seconds a page...", catalog.source());
            let fetched = catalog
                .update(|so_far| {
                    print!("\r{so_far} kinds of signal");
                    let _ = std::io::stdout().flush();
                })
                .map_err(|reason| anyhow!(reason))?;
            println!(
                "\r{} kinds of signal, kept in {}",
                fetched.signals.len(),
                catalog.path().display()
            );
        }
        DataAction::Status => {
            let catalog = SigidCache::new(&cache_dir());
            println!("signal catalogue: {}", catalog.source());
            let state = match (catalog.load(), catalog.is_fresh()) {
                (None, _) => "not fetched: hugin-ctl data signals".to_string(),
                (Some(known), true) => format!("{} kinds of signal", known.signals.len()),
                (Some(known), false) => format!(
                    "{} kinds of signal, more than a month old",
                    known.signals.len()
                ),
            };
            println!("kept in:   {} ({state})", catalog.path().display());
            println!("schedules: {}", cache.url());
            let state = match (cache.path().exists(), cache.is_fresh()) {
                (false, _) => "not fetched",
                (true, true) => "fetched within the last week",
                (true, false) => "more than a week old",
            };
            println!("kept in:   {} ({state})", cache.path().display());
            println!("space weather: {}", weather.url());
            let state = match weather.load() {
                Some((now, _)) => now.summary(),
                None => "not fetched, or days old".to_string(),
            };
            println!("kept in:   {} ({state})", weather.dir().display());
        }
    }
    Ok(())
}
