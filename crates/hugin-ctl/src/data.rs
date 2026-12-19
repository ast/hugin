//! `hugin-ctl data`: fetching what Hugin knows from elsewhere.

use anyhow::{Result, anyhow};
use clap::Subcommand;
use hugin_bandplan::{UtcTime, cache_dir};
use hugin_data::{EibiCache, SwpcCache};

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
        DataAction::Status => {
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
