use hugin_sigid::Catalog;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// The Signal Identification Guide's query interface.
const API_URL: &str = "https://www.sigidwiki.com/api.php";

/// Every kind of signal that is listed with a frequency, with the facts
/// of it: where, how wide, how received and modulated, and from where.
const QUERY: &str = "[[Frequencies::+]]|?Frequencies|?Bandwidth|?Mode|?Modulation|?Location";

/// Kinds asked for at once: as many as the wiki gives.
const PAGE: u64 = 500;

/// The wiki asks robots to wait this long between requests.
const PACE: Duration = Duration::from_secs(10);

/// More pages than this is not the catalogue but something gone wrong.
const MAX_PAGES: usize = 40;

/// A page of five hundred kinds is some 150 kilobytes.
const MAX_BYTES: u64 = 8 * 1024 * 1024;

/// The catalogue changes slowly: it is good for this long.
const FRESH_FOR: Duration = Duration::from_secs(30 * 86_400);

const TIMEOUT: Duration = Duration::from_secs(60);

/// The catalogue of known kinds of signal, in the cache directory.
///
/// It is fetched only when the user asks for it, never by itself: the
/// wiki states no terms for its contents, so the program takes the facts
/// it needs, on request, at the pace the wiki asks of robots, and keeps
/// them on this machine only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SigidCache {
    path: PathBuf,
    url: String,
    pace: Duration,
}

impl SigidCache {
    pub fn new(cache_dir: &Path) -> Self {
        SigidCache {
            path: cache_dir.join("sigidwiki").join("signals.json"),
            url: API_URL.to_string(),
            pace: PACE,
        }
    }

    /// The same, fetched from somewhere else and at another pace.
    pub fn from_url(mut self, url: &str, pace: Duration) -> Self {
        self.url = url.to_string();
        self.pace = pace;
        self
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Where it comes from, for saying so.
    pub fn source(&self) -> &str {
        &self.url
    }

    /// Whether the catalogue is there and less than a month old.
    pub fn is_fresh(&self) -> bool {
        std::fs::metadata(&self.path)
            .and_then(|metadata| metadata.modified())
            .is_ok_and(|modified| {
                SystemTime::now()
                    .duration_since(modified)
                    .is_ok_and(|age| age < FRESH_FOR)
            })
    }

    /// The catalogue as last fetched, if it has been.
    pub fn load(&self) -> Option<Catalog> {
        let text = std::fs::read_to_string(&self.path).ok()?;
        serde_json::from_str(&text).ok()
    }

    /// Fetches the catalogue, page by page with a pause between, and
    /// keeps it. `progress` is told how many kinds have come so far.
    /// This takes as many times ten seconds as there are pages.
    pub fn update(&self, mut progress: impl FnMut(usize)) -> Result<Catalog, String> {
        let agent = crate::agent(TIMEOUT);
        let mut catalog = Catalog::default();
        let mut offset = Some(0u64);
        let mut pages = 0;
        while let Some(from) = offset {
            if pages == MAX_PAGES {
                return Err(format!("{}: more pages than a catalogue has", self.url));
            }
            if pages > 0 {
                std::thread::sleep(self.pace);
            }
            pages += 1;
            let query = format!("{QUERY}|limit={PAGE}|offset={from}");
            let text = agent
                .get(&self.url)
                .query("action", "ask")
                .query("format", "json")
                .query("query", &query)
                .call()
                .and_then(|mut response| {
                    response
                        .body_mut()
                        .with_config()
                        .limit(MAX_BYTES)
                        .read_to_string()
                })
                .map_err(|err| format!("{}: {err}", self.url))?;
            let (signals, next) =
                Catalog::from_ask(&text).map_err(|reason| format!("{}: {reason}", self.url))?;
            // An answer that goes nowhere must not be asked for for ever.
            offset = next.filter(|next| *next > from && !signals.is_empty());
            catalog.signals.extend(signals);
            progress(catalog.signals.len());
        }
        if catalog.signals.is_empty() {
            return Err(format!("{}: the catalogue came empty", self.url));
        }

        let write = || -> std::io::Result<()> {
            if let Some(dir) = self.path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let text = serde_json::to_string(&catalog).unwrap_or_default();
            let mut partial = self.path.clone().into_os_string();
            partial.push(".part");
            std::fs::write(&partial, text)?;
            std::fs::rename(&partial, &self.path)
        };
        write().map_err(|err| format!("{}: {err}", self.path.display()))?;
        Ok(catalog)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_server::{ok, serve};

    fn page(name: &str, next: Option<u64>) -> String {
        let more = next.map_or(String::new(), |next| {
            format!("\"query-continue-offset\": {next}, ")
        });
        ok(&format!(
            r#"{{{more}"query": {{"results": {{"{name}": {{"printouts": {{
                "Frequencies": [7074000], "Bandwidth": [50], "Mode": ["USB"],
                "Modulation": ["FSK"], "Location": []}},
                "fullurl": "https://example.org/{name}"}}}}}}}}"#
        ))
    }

    #[test]
    fn the_catalogue_is_fetched_page_by_page_and_kept() {
        let dir = tempfile::tempdir().unwrap();
        let (base, server) = serve(vec![page("First", Some(500)), page("Second", None)]);
        let cache =
            SigidCache::new(dir.path()).from_url(&format!("{base}/api.php"), Duration::ZERO);
        assert!(!cache.is_fresh());
        assert_eq!(cache.load(), None);

        let mut seen = Vec::new();
        let catalog = cache.update(|so_far| seen.push(so_far)).unwrap();
        assert_eq!(seen, [1, 2]);
        assert_eq!(catalog.signals.len(), 2);
        assert_eq!(catalog.signals[1].name, "Second");
        assert!(cache.is_fresh());
        assert_eq!(cache.load(), Some(catalog));

        let asked = server.join().unwrap();
        assert!(asked[0].starts_with("GET /api.php?action=ask&format=json&query="));
        assert!(asked[0].contains("offset%3D0"), "{}", asked[0]);
        assert!(asked[1].contains("offset%3D500"), "{}", asked[1]);
        assert!(asked[0].to_lowercase().contains("user-agent: hugin/"));
    }

    #[test]
    fn what_is_not_a_catalogue_is_not_kept() {
        let dir = tempfile::tempdir().unwrap();
        let (base, server) = serve(vec![
            ok(r#"{"error": {"info": "too many requests"}}"#),
            ok(r#"{"query": {"results": []}}"#),
        ]);
        let cache =
            SigidCache::new(dir.path()).from_url(&format!("{base}/api.php"), Duration::ZERO);
        assert!(
            cache
                .update(|_| {})
                .unwrap_err()
                .contains("too many requests")
        );
        assert!(cache.update(|_| {}).unwrap_err().contains("came empty"));
        assert!(!cache.path().exists());
        server.join().unwrap();
    }
}
