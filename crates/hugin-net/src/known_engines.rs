use crate::{Known, NetError, PublicKey};
use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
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

/// Begins the entry of an engine remembered by name.
const NAME_PREFIX: &str = "name:";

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
            // The key is the last two words; what stands before them is
            // the engine, which as a name may have spaces in it.
            let mut words = line.rsplitn(3, char::is_whitespace);
            let (Some(base64), Some(kind), Some(host)) = (words.next(), words.next(), words.next())
            else {
                return Err(bad("expected 'HOST:PORT ed25519 BASE64'".into()));
            };
            let key = format!("{kind} {base64}")
                .parse()
                .map_err(|err: NetError| bad(err.to_string()))?;
            entries.push((host.trim_end().to_string(), key));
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

    /// What an engine asked for by the name it announces is remembered
    /// under: the name, whatever its address is at the moment, so that
    /// another machine cannot take the name and be taken for it.
    pub fn name_label(name: &str) -> String {
        format!("{NAME_PREFIX}{}", name.trim().to_lowercase())
    }

    /// The name, if `label` is one an engine is remembered under by name.
    pub fn name_of(label: &str) -> Option<&str> {
        label.strip_prefix(NAME_PREFIX)
    }

    /// The addresses and names of the engines met, each once, in the
    /// order met.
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
            .read(true)
            .append(true)
            .create(true)
            .mode(0o600)
            .open(&self.path)
            .map_err(file)?;
        // On a line of its own, also after one that was left unended,
        // and in one write, so that two programs do not mix theirs.
        let mut line = String::new();
        let len = out.metadata().map_err(file)?.len();
        if len > 0 {
            let mut last = [0u8; 1];
            out.seek(SeekFrom::End(-1)).map_err(file)?;
            out.read_exact(&mut last).map_err(file)?;
            if last != *b"\n" {
                line.push('\n');
            }
        }
        line.push_str(&format!("{host} {}\n", key.to_text()));
        out.write_all(line.as_bytes()).map_err(file)?;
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
    fn an_engine_is_remembered_by_name_too_spaces_and_all() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("known_engines");
        let key = PublicKey([4; 32]);
        let label = KnownEngines::name_label("Bench Test");
        assert_eq!(label, "name:bench test");
        let mut known = KnownEngines::load(&path).unwrap();
        known.pin(&label, &key).unwrap();
        let reloaded = KnownEngines::load(&path).unwrap();
        assert_eq!(reloaded.check(&label, &key), Known::Same);
        assert_eq!(KnownEngines::name_of(&label), Some("bench test"));
        assert_eq!(KnownEngines::name_of("10.0.0.1:7373"), None);
    }

    #[test]
    fn a_file_whose_last_line_is_not_ended_is_not_spoilt() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("known_engines");
        let (old, new) = (PublicKey([5; 32]), PublicKey([6; 32]));
        std::fs::write(&path, format!("old:7373 {}", old.to_text())).unwrap();
        let mut known = KnownEngines::load(&path).unwrap();
        known.pin("new:7373", &new).unwrap();
        let reloaded = KnownEngines::load(&path).unwrap();
        assert_eq!(reloaded.check("old:7373", &old), Known::Same);
        assert_eq!(reloaded.check("new:7373", &new), Known::Same);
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
