//! `hugin-ctl data`: fetching what Hugin knows from elsewhere.

use anyhow::{Result, anyhow};
use clap::Subcommand;
use hugin_bandplan::{UtcTime, cache_dir};
use hugin_data::EibiCache;

#[derive(Debug, Subcommand)]
pub enum DataAction {
    /// Fetch the EiBi broadcast schedules of the season, if those at hand
    /// are missing or more than a week old. They are free to use and come
    /// from www.eibispace.de; the request says nothing of the user.
    Update {
        /// Ask the server even if the file at hand is recent.
        #[arg(long)]
        force: bool,
    },
    /// Say what has been fetched and where it is kept.
    Status,
}

pub fn run(action: DataAction) -> Result<()> {
    let cache = EibiCache::new(&cache_dir(), UtcTime::now());
    match action {
        DataAction::Update { force } => {
            if !force && cache.is_fresh() {
                println!("{} is less than a week old", cache.path().display());
                return Ok(());
            }
            let fetched = cache.update().map_err(|reason| anyhow!(reason))?;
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
        }
        DataAction::Status => {
            println!("schedules: {}", cache.url());
            let state = match (cache.path().exists(), cache.is_fresh()) {
                (false, _) => "not fetched",
                (true, true) => "fetched within the last week",
                (true, false) => "more than a week old",
            };
            println!("kept in:   {} ({state})", cache.path().display());
        }
    }
    Ok(())
}
