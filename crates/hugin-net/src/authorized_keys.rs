use crate::{Grant, NetError, PublicKey};
use hugin_proto::Access;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;
use tracing::{info, warn};

/// The keys an engine lets in: one `ed25519 BASE64 NAME [listen]` per
/// line, as ssh keeps its authorised keys. A key marked `listen` may
/// subscribe and ask, but not command. The file is the user's: the
/// engine only reads it, again whenever it has changed.
#[derive(Debug)]
pub struct AuthorizedKeys {
    path: PathBuf,
    read: Mutex<Read>,
}

/// The list in force, and the file it was read from as it then was.
#[derive(Debug)]
struct Read {
    stamp: Option<Stamp>,
    entries: Vec<(PublicKey, Grant)>,
}

/// What tells one state of the file from another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stamp {
    modified: SystemTime,
    len: u64,
}

impl AuthorizedKeys {
    /// A file that is not there is a list with nobody on it.
    pub fn load(path: &Path) -> Result<AuthorizedKeys, NetError> {
        Ok(AuthorizedKeys {
            path: path.to_path_buf(),
            read: Mutex::new(read(path)?),
        })
    }

    /// Where a user's list is kept: `~/.config/hugin/authorized_keys`.
    pub fn default_path() -> PathBuf {
        crate::KnownEngines::default_path().with_file_name("authorized_keys")
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// What `key` may do, if it is on the list as the file now has it.
    /// The last line for a key is the one that counts.
    pub fn grant(&self, key: &PublicKey) -> Option<Grant> {
        let mut list = self.read.lock().unwrap_or_else(|err| err.into_inner());
        if stamp(&self.path) != list.stamp {
            match read(&self.path) {
                Ok(new) => {
                    info!(
                        file = %self.path.display(),
                        keys = new.entries.len(),
                        "the authorised keys were read again"
                    );
                    *list = new;
                }
                // A mistake in the file lets nobody in and puts nobody
                // out: the list stays as it was until the file is right.
                // Said once for each state the file is found in.
                Err(err) => {
                    warn!(%err, "the authorised keys could not be read; the list stays as it was");
                    list.stamp = stamp(&self.path);
                }
            }
        }
        let (_, grant) = list.entries.iter().rev().find(|(known, _)| known == key)?;
        Some(grant.clone())
    }
}

fn stamp(path: &Path) -> Option<Stamp> {
    let meta = fs::metadata(path).ok()?;
    Some(Stamp {
        modified: meta.modified().ok()?,
        len: meta.len(),
    })
}

fn read(path: &Path) -> Result<Read, NetError> {
    // The stamp is taken first: a file changed while it is read then
    // differs from its stamp, and is read once more.
    let stamp = stamp(path);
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
        let entry = entry(line).map_err(|reason| NetError::BadAuthorizedKeys {
            path: path.to_path_buf(),
            line: index + 1,
            reason,
        })?;
        entries.push(entry);
    }
    Ok(Read { stamp, entries })
}

fn entry(line: &str) -> Result<(PublicKey, Grant), String> {
    const EXPECTED: &str = "expected 'ed25519 BASE64 NAME' or 'ed25519 BASE64 NAME listen'";
    let mut words = line.split_whitespace();
    let (Some(kind), Some(base64), Some(name)) = (words.next(), words.next(), words.next()) else {
        return Err(EXPECTED.into());
    };
    let access = match (words.next(), words.next()) {
        (None, _) => Access::Control,
        (Some("listen"), None) => Access::Listen,
        _ => return Err(EXPECTED.into()),
    };
    let key = format!("{kind} {base64}")
        .parse()
        .map_err(|err: NetError| err.to_string())?;
    let grant = Grant {
        name: name.to_string(),
        access,
    };
    Ok((key, grant))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn line(key: &PublicKey, rest: &str) -> String {
        format!("{} {rest}\n", key.to_text())
    }

    /// Writes the file with a time of its own, as an edit a while later
    /// would have.
    fn write(path: &Path, text: &str, age: u64) {
        fs::write(path, text).unwrap();
        let file = fs::File::options().write(true).open(path).unwrap();
        file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000 + age))
            .unwrap();
    }

    #[test]
    fn a_listed_key_is_granted_and_another_is_not() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("authorized_keys");
        let (mine, other) = (PublicKey([1; 32]), PublicKey([2; 32]));
        write(
            &path,
            &format!("# who may come in\n\n{}", line(&mine, "albin@fractal")),
            0,
        );
        let keys = AuthorizedKeys::load(&path).unwrap();
        let grant = keys.grant(&mine).unwrap();
        assert_eq!(grant.name, "albin@fractal");
        assert_eq!(grant.access, Access::Control);
        assert_eq!(keys.grant(&other), None);
    }

    #[test]
    fn listen_is_a_grant_of_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("authorized_keys");
        let key = PublicKey([3; 32]);
        write(&path, &line(&key, "guest listen"), 0);
        let grant = AuthorizedKeys::load(&path).unwrap().grant(&key).unwrap();
        assert_eq!(
            (grant.name.as_str(), grant.access),
            ("guest", Access::Listen)
        );
    }

    #[test]
    fn the_last_line_for_a_key_counts() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("authorized_keys");
        let key = PublicKey([4; 32]);
        write(
            &path,
            &format!("{}{}", line(&key, "first"), line(&key, "second listen")),
            0,
        );
        let grant = AuthorizedKeys::load(&path).unwrap().grant(&key).unwrap();
        assert_eq!(
            (grant.name.as_str(), grant.access),
            ("second", Access::Listen)
        );
    }

    #[test]
    fn a_line_that_cannot_be_read_is_named() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("authorized_keys");
        let key = PublicKey([5; 32]);
        for bad in [
            "ed25519 nonsense someone\n".to_string(),
            // No name.
            format!("{}\n", key.to_text()),
            // Neither nothing nor `listen`.
            line(&key, "someone admin"),
            line(&key, "someone listen more"),
        ] {
            write(&path, &format!("# fine\n{bad}"), 0);
            let err = AuthorizedKeys::load(&path).unwrap_err().to_string();
            assert!(err.contains("line 2"), "{bad}: {err}");
        }
    }

    #[test]
    fn a_file_changed_is_read_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("authorized_keys");
        let (first, second) = (PublicKey([6; 32]), PublicKey([7; 32]));
        write(&path, &line(&first, "first"), 0);
        let keys = AuthorizedKeys::load(&path).unwrap();
        assert!(keys.grant(&first).is_some());
        write(&path, &line(&second, "second"), 60);
        assert!(keys.grant(&second).is_some());
        assert_eq!(keys.grant(&first), None);
        // Taken away altogether: nobody is let in.
        fs::remove_file(&path).unwrap();
        assert_eq!(keys.grant(&second), None);
    }

    #[test]
    fn a_file_spoilt_while_running_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("authorized_keys");
        let (key, other) = (PublicKey([8; 32]), PublicKey([9; 32]));
        write(&path, &line(&key, "mine"), 0);
        let keys = AuthorizedKeys::load(&path).unwrap();
        write(&path, &format!("{}half a li", line(&other, "other")), 60);
        assert!(keys.grant(&key).is_some());
        assert_eq!(keys.grant(&other), None);
        // And mended, it counts again.
        write(&path, &line(&other, "other"), 120);
        assert!(keys.grant(&other).is_some());
        assert_eq!(keys.grant(&key), None);
    }

    #[test]
    fn a_missing_file_admits_nobody() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("none").join("authorized_keys");
        let keys = AuthorizedKeys::load(&path).unwrap();
        assert_eq!(keys.grant(&PublicKey([1; 32])), None);
        // Written later, it is found.
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        write(&path, &line(&PublicKey([1; 32]), "late"), 0);
        assert!(keys.grant(&PublicKey([1; 32])).is_some());
    }
}
