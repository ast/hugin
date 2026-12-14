//! `hugin-ctl identify`: what kind of signal something may be.

use anyhow::{Result, bail};
use hugin_bandplan::cache_dir;
use hugin_data::SigidCache;

pub fn run(freq_hz: f64, width_hz: Option<f64>, most: usize) -> Result<()> {
    let Some(catalog) = SigidCache::new(&cache_dir()).load() else {
        bail!("the catalogue of known signals has not been fetched: hugin-ctl data signals");
    };
    let candidates = catalog.identify(freq_hz, width_hz, most);
    if candidates.is_empty() {
        println!("nothing in the catalogue fits");
        return Ok(());
    }
    for candidate in &candidates {
        let signal = candidate.signal;
        println!("{:>3.0} %  {}", candidate.score * 100.0, signal.name);
        let summary = signal.summary();
        if !summary.is_empty() {
            println!("       {summary}");
        }
        println!("       {}", candidate.why);
        println!("       {}", signal.url);
    }
    println!("How well each fits is for ranking them, not a likelihood. From sigidwiki.com.");
    Ok(())
}
