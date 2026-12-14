use hugin_bandplan::{EIBI_DIR, UtcTime, eibi};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// How old the schedules may get before they are asked for again. The
/// file changes a few times a season.
const FRESH_FOR: Duration = Duration::from_secs(7 * 86_400);

/// A schedule file is some hundred kilobytes; more than this is not one.
const MAX_BYTES: u64 = 16 * 1024 * 1024;

/// A season's file lists thousands of transmissions; fewer than this and
/// what came is something else, such as an error page.
const MIN_STATIONS: usize = 100;

const TIMEOUT: Duration = Duration::from_secs(30);

/// What a fetch came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fetched {
    pub path: PathBuf,
    /// The file is new or has changed; otherwise the one there was is
    /// still what the server has.
    pub changed: bool,
    /// Transmissions in the file.
    pub stations: usize,
}

/// The EiBi schedule file of one season, in the cache directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EibiCache {
    path: PathBuf,
    url: String,
}

impl EibiCache {
    /// The file of the season `now` is in, inside `cache_dir`.
    pub fn new(cache_dir: &Path, now: UtcTime) -> Self {
        EibiCache {
            path: cache_dir.join(EIBI_DIR).join(eibi::file_name(now)),
            url: eibi::url(now),
        }
    }

    /// The same, fetched from somewhere else.
    pub fn from_url(mut self, url: &str) -> Self {
        self.url = url.to_string();
        self
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    /// Where the server's date of the file is remembered, for asking
    /// only for a newer one.
    fn stamp_path(&self) -> PathBuf {
        let mut name = self.path.clone().into_os_string();
        name.push(".modified");
        PathBuf::from(name)
    }

    /// Whether the file is there and was fetched, or found unchanged,
    /// within the last week.
    pub fn is_fresh(&self) -> bool {
        std::fs::metadata(&self.path)
            .and_then(|metadata| metadata.modified())
            .is_ok_and(|modified| {
                SystemTime::now()
                    .duration_since(modified)
                    .is_ok_and(|age| age < FRESH_FOR)
            })
    }

    /// Fetches the file, or finds that the one there is still current.
    pub fn update(&self) -> Result<Fetched, String> {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(TIMEOUT))
            .user_agent(concat!("hugin/", env!("CARGO_PKG_VERSION")))
            .build()
            .into();
        let mut request = agent.get(&self.url);
        let known = std::fs::read_to_string(self.stamp_path()).ok();
        if let Some(known) = known.as_deref().filter(|_| self.path.exists()) {
            request = request.header("If-Modified-Since", known.trim());
        }
        let mut response = request
            .call()
            .map_err(|err| format!("{}: {err}", self.url))?;

        if response.status().as_u16() == 304 {
            // Still current: as good as fetched now.
            let file = std::fs::File::options()
                .write(true)
                .open(&self.path)
                .and_then(|file| file.set_modified(SystemTime::now()));
            file.map_err(|err| format!("{}: {err}", self.path.display()))?;
            let bytes = std::fs::read(&self.path).unwrap_or_default();
            return Ok(Fetched {
                path: self.path.clone(),
                changed: false,
                stations: eibi::parse(&eibi::decode(&bytes)).0.len(),
            });
        }
        if response.status().as_u16() != 200 {
            return Err(format!("{}: answered {}", self.url, response.status()));
        }
        let modified = response
            .headers()
            .get("last-modified")
            .and_then(|value| value.to_str().ok())
            .map(str::to_string);
        let bytes = response
            .body_mut()
            .with_config()
            .limit(MAX_BYTES)
            .read_to_vec()
            .map_err(|err| format!("{}: {err}", self.url))?;
        let stations = eibi::parse(&eibi::decode(&bytes)).0.len();
        if stations < MIN_STATIONS {
            return Err(format!(
                "{}: what came is not a schedule ({stations} transmissions)",
                self.url
            ));
        }

        let write = || -> std::io::Result<()> {
            if let Some(dir) = self.path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            // Whole or not at all: a reader never sees half a file.
            let mut partial = self.path.clone().into_os_string();
            partial.push(".part");
            std::fs::write(&partial, &bytes)?;
            std::fs::rename(&partial, &self.path)?;
            match &modified {
                Some(modified) => std::fs::write(self.stamp_path(), modified),
                None => {
                    let _ = std::fs::remove_file(self.stamp_path());
                    Ok(())
                }
            }
        };
        write().map_err(|err| format!("{}: {err}", self.path.display()))?;
        Ok(Fetched {
            path: self.path.clone(),
            changed: true,
            stations,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    const NOW: UtcTime = UtcTime(1_797_249_600);

    /// A schedule of so many transmissions.
    fn schedule(lines: usize) -> String {
        let mut text = String::from("kHz;Time;Days;ITU;Station;Lng;Target;Remarks;P;Start;Stop;\n");
        for index in 0..lines {
            text.push_str(&format!(
                "{};0000-2400;;D;Station {index};E;Eu;;1;;\n",
                6000 + index
            ));
        }
        text
    }

    /// Serves `answers` to one request each, and tells what was asked:
    /// the head of every request.
    fn serve(answers: Vec<String>) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/sked.csv", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let mut asked = Vec::new();
            for answer in answers {
                let (mut stream, _) = listener.accept().unwrap();
                let mut head = String::new();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                        break;
                    }
                    head.push_str(&line);
                }
                asked.push(head);
                stream.write_all(answer.as_bytes()).unwrap();
            }
            asked
        });
        (url, server)
    }

    fn ok(body: &str) -> String {
        format!(
            "HTTP/1.1 200 OK\r\nLast-Modified: Sat, 05 Dec 2026 16:49:26 GMT\r\n\
             Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    }

    #[test]
    fn a_file_is_fetched_once_and_then_only_asked_after() {
        let dir = tempfile::tempdir().unwrap();
        let (url, server) = serve(vec![
            ok(&schedule(150)),
            "HTTP/1.1 304 Not Modified\r\nConnection: close\r\n\r\n".to_string(),
        ]);
        let cache = EibiCache::new(dir.path(), NOW).from_url(&url);
        assert!(cache.path().ends_with("eibi/sked-b26.csv"));
        assert!(!cache.is_fresh());

        let first = cache.update().unwrap();
        assert!(first.changed);
        assert_eq!(first.stations, 150);
        assert!(cache.is_fresh());
        assert_eq!(
            std::fs::read_to_string(cache.path()).unwrap(),
            schedule(150)
        );

        let second = cache.update().unwrap();
        assert!(!second.changed);
        assert_eq!(second.stations, 150);

        let asked = server.join().unwrap();
        assert!(!asked[0].to_lowercase().contains("if-modified-since"));
        assert!(
            asked[1]
                .to_lowercase()
                .contains("if-modified-since: sat, 05 dec 2026 16:49:26 gmt"),
            "{}",
            asked[1]
        );
        // Who asks is the program, and nothing more is said.
        assert!(asked[0].to_lowercase().contains("user-agent: hugin/"));
    }

    #[test]
    fn what_is_not_a_schedule_is_not_kept() {
        let dir = tempfile::tempdir().unwrap();
        let (url, server) = serve(vec![
            ok("<html>moved</html>"),
            "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string(),
        ]);
        let cache = EibiCache::new(dir.path(), NOW).from_url(&url);
        assert!(cache.update().unwrap_err().contains("not a schedule"));
        assert!(cache.update().is_err());
        assert!(!cache.path().exists());
        server.join().unwrap();
    }
}
