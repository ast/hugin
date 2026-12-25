use crate::{Known, NetError, PublicKey};
use std::fs;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

/// The engines a client has met, each with the key it showed: one
/// `HOST:PORT ed25519 BASE64` per line, as ssh keeps its known hosts.
/// The user may edit the file; the program only ever adds a line.
#[derive(Debug)]
pub struct KnownEngines {
    path: PathBuf,
    entries: Vec<(String, PublicKey)>,
}

impl KnownEngines {
    /// A file that is not there is one with no engines in it.
    pub fn load(path: &Path) -> Result<KnownEngines, NetError> {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(source) => {
                return Err(NetError::File {
                    path: path.to_path_buf(),
                    source,
                });
            }
        };
        let mut entries = Vec::new();
        for (index, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let bad = |reason: String| NetError::BadKnownEngines {
                path: path.to_path_buf(),
                line: index + 1,
                reason,
            };
            let (host, key) = line
                .split_once(char::is_whitespace)
                .ok_or_else(|| bad("expected 'HOST:PORT ed25519 BASE64'".into()))?;
            let key = key.parse().map_err(|err: NetError| bad(err.to_string()))?;
            entries.push((host.to_string(), key));
        }
        Ok(KnownEngines {
            path: path.to_path_buf(),
            entries,
        })
    }

    /// Where a user's list is kept: `~/.config/hugin/known_engines`.
    pub fn default_path() -> PathBuf {
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
            .unwrap_or_else(std::env::temp_dir);
        config.join("hugin").join("known_engines")
    }

    /// The key remembered for an address. The last line for it is the
    /// one that counts.
    pub fn pinned(&self, host: &str) -> Option<PublicKey> {
        let (_, key) = self.entries.iter().rev().find(|(known, _)| known == host)?;
        Some(*key)
    }

    /// The addresses of the engines met, each once, in the order met.
    pub fn hosts(&self) -> Vec<String> {
        let mut hosts: Vec<String> = Vec::new();
        for (host, _) in &self.entries {
            if !hosts.contains(host) {
                hosts.push(host.clone());
            }
        }
        hosts
    }

    pub fn check(&self, host: &str, key: &PublicKey) -> Known {
        match self.pinned(host).as_ref() {
            None => Known::New,
            Some(pinned) if pinned == key => Known::Same,
            Some(pinned) => Known::Changed { pinned: *pinned },
        }
    }

    /// Remembers an engine's key, here and in the file.
    pub fn pin(&mut self, host: &str, key: &PublicKey) -> Result<(), NetError> {
        let file = |source| NetError::File {
            path: self.path.clone(),
            source,
        };
        if let Some(dir) = self.path.parent() {
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(dir)
                .map_err(file)?;
        }
        let mut out = fs::OpenOptions::new()
            .append(true)
            .create(true)
            .mode(0o600)
            .open(&self.path)
            .map_err(file)?;
        writeln!(out, "{host} {}", key.to_text()).map_err(file)?;
        self.entries.push((host.to_string(), *key));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Known, PublicKey};

    #[test]
    fn an_engine_is_new_then_the_same_then_changed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config").join("known_engines");
        let (key, other) = (PublicKey([1; 32]), PublicKey([2; 32]));

        let mut known = KnownEngines::load(&path).unwrap();
        assert_eq!(known.check("shack.local:7373", &key), Known::New);
        known.pin("shack.local:7373", &key).unwrap();
        assert_eq!(known.check("shack.local:7373", &key), Known::Same);

        let reloaded = KnownEngines::load(&path).unwrap();
        assert_eq!(reloaded.check("shack.local:7373", &key), Known::Same);
        assert_eq!(
            reloaded.check("shack.local:7373", &other),
            Known::Changed { pinned: key }
        );
        // Another address is another entry, whatever the key.
        assert_eq!(reloaded.check("10.0.0.1:7373", &key), Known::New);
        assert_eq!(reloaded.hosts(), ["shack.local:7373"]);
    }

    #[test]
    fn what_the_user_wrote_in_the_file_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("known_engines");
        let line = format!("old:7373 {}", PublicKey([3; 32]).to_text());
        std::fs::write(&path, format!("# mine\n\n{line}\n")).unwrap();

        let mut known = KnownEngines::load(&path).unwrap();
        known.pin("new:7373", &PublicKey([4; 32])).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.starts_with(&format!("# mine\n\n{line}\n")), "{text}");
        assert!(text.ends_with(&format!("new:7373 {}\n", PublicKey([4; 32]).to_text())));
    }

    #[test]
    fn a_line_that_cannot_be_read_is_named() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("known_engines");
        std::fs::write(&path, "# fine\nshack:7373 ed25519 nonsense\n").unwrap();
        let err = KnownEngines::load(&path).unwrap_err().to_string();
        assert!(err.contains("line 2"), "{err}");
    }
}
