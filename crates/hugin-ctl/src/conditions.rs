//! `hugin-ctl conditions`: the sun, the space weather and what they
//! suggest of the bands, at the receiver.

use hugin_bandplan::{Plan, UtcTime, cache_dir, config_dir};
use hugin_data::SwpcCache;
use hugin_prop::Report;
use hugin_types::Location;

pub fn run(place: Location, region: u8) {
    let now = UtcTime::now();
    let (plan, _) = Plan::load(region, &config_dir(), &cache_dir(), now);
    let report = Report::new(place, SwpcCache::new(&cache_dir()).load(), &plan, now);
    println!("place:    {place}");
    println!("sun:      {}", report.sun_line());
    let (Some(weather), Some(estimate)) = (report.weather_line(), report.estimate_line()) else {
        println!("weather:  not fetched: hugin-ctl data update");
        return;
    };
    println!("weather:  {weather}");
    println!("estimate: {estimate}");
    for band in &report.bands {
        println!(
            "  {:<8} {:<10} {}",
            band.name,
            band.kind.name(),
            band.rating.name()
        );
    }
    println!("A rule of thumb from the sun's height and the space weather, not a measurement.");
}
