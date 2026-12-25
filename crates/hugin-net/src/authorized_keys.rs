use crate::{Grant, NetError, PublicKey};
use hugin_proto::Access;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tracing::{info, warn};

/// The keys an engine lets in: one `ed25519 BASE64 NAME [listen]` per
/// line, as ssh keeps its authorised keys. A key marked `listen` may
/// subscribe and ask, but not command. The file is the user's: the
/// engine only reads it, anew for every client that comes.
#[derive(Debug)]
pub struct AuthorizedKeys {
    path: PathBuf,
    read: Mutex<Read>,
}

/// The list in force, and the file as it was last looked at: whether
/// it could be used or not.
#[derive(Debug)]
struct Read {
    seen: Seen,
    entries: Vec<(PublicKey, Grant)>,
}

/// What a look at the file found.
#[derive(Debug, PartialEq, Eq)]
enum Seen {
    /// What stands in it; nothing, for a file that is not there.
    Text(String),
    /// It could not be read at all, and why.
    Unreadable(String),
}

impl AuthorizedKeys {
    /// A file that is not there is a list with nobody on it.
    pub fn load(path: &Path) -> Result<AuthorizedKeys, NetError> {
        let text = text(path)?;
        let entries = entries(path, &text)?;
        Ok(AuthorizedKeys {
            path: path.to_path_buf(),
            read: Mutex::new(Read {
                seen: Seen::Text(text),
                entries,
            }),
        })
    }

    /// Where a user's list is kept: `~/.config/hugin/authorized_keys`.
    /// `None` for one without a home: there is then no place that is
    /// surely its own, and the list must be named.
    pub fn default_path() -> Option<PathBuf> {
        default_path_in(
            std::env::var_os("XDG_CONFIG_HOME"),
            std::env::var_os("HOME"),
        )
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// What `key` may do, if it is on the list as the file now has it.
    /// The last line for a key is the one that counts.
    ///
    /// The file is looked at every time: it is small, clients come
    /// seldom, and neither its time nor its size can be trusted to tell
    /// that a key in it was exchanged for another.
    pub fn grant(&self, key: &PublicKey) -> Option<Grant> {
        let seen = match text(&self.path) {
            Ok(text) => Seen::Text(text),
            Err(err) => Seen::Unreadable(err.to_string()),
        };
        let mut list = self.read.lock().unwrap_or_else(|err| err.into_inner());
        if seen != list.seen {
            let new = match &seen {
                Seen::Text(text) => entries(&self.path, text).map_err(|err| err.to_string()),
                Seen::Unreadable(why) => Err(why.clone()),
            };
            match new {
                Ok(entries) => {
                    info!(
                        file = %self.path.display(),
                        keys = entries.len(),
                        "the authorised keys were read again"
                    );
                    list.entries = entries;
                }
                // A mistake in the file lets nobody in and puts nobody
                // out: the list stays as it was until the file is right.
                // Said once for each state the file is found in.
                Err(err) => {
                    warn!(%err, "the authorised keys cannot be used; the list stays as it was");
                }
            }
            list.seen = seen;
        }
        let (_, grant) = list.entries.iter().rev().find(|(known, _)| known == key)?;
        Some(grant.clone())
    }
}

fn default_path_in(xdg_config: Option<OsString>, home: Option<OsString>) -> Option<PathBuf> {
    let config = xdg_config
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| {
            home.map(PathBuf::from)
                .filter(|path| path.is_absolute())
                .map(|home| home.join(".config"))
        })?;
    Some(config.join("hugin").join("authorized_keys"))
}

/// What stands in the file; nothing, if it is not there.
fn text(path: &Path) -> Result<String, NetError> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(source) => Err(NetError::File {
            path: path.to_path_buf(),
            source,
        }),
    }
}

fn entries(path: &Path, text: &str) -> Result<Vec<(PublicKey, Grant)>, NetError> {
    let bad = |line: usize, reason: String| NetError::BadAuthorizedKeys {
        path: path.to_path_buf(),
        line,
        reason,
    };
    // A last line that is not ended may be one that is still being
    // written: half of "NAME listen" is "NAME", which may command.
    if !text.is_empty() && !text.ends_with('\n') {
        return Err(bad(
            text.lines().count(),
            "the line is not ended (the file may be half written)".into(),
        ));
    }
    let mut entries = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        entries.push(entry(line).map_err(|reason| bad(index + 1, reason))?);
    }
    Ok(entries)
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
    use std::time::{Duration, SystemTime};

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
    fn a_key_exchanged_for_another_is_noticed_whatever_the_file_says_of_its_age() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("authorized_keys");
        let (old, new) = (PublicKey([6; 32]), PublicKey([7; 32]));
        write(&path, &line(&old, "mine"), 0);
        let keys = AuthorizedKeys::load(&path).unwrap();
        assert!(keys.grant(&old).is_some());
        // As long as before, and no younger: as in a store where every
        // file has the same time, or copied with its time kept.
        write(&path, &line(&new, "mine"), 0);
        assert_eq!(keys.grant(&old), None);
        assert!(keys.grant(&new).is_some());
    }

    #[test]
    fn a_last_line_left_unended_is_not_taken() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("authorized_keys");
        let (key, guest) = (PublicKey([8; 32]), PublicKey([9; 32]));
        write(&path, &line(&key, "mine"), 0);
        let keys = AuthorizedKeys::load(&path).unwrap();
        // Caught while " listen" was yet to be written.
        write(
            &path,
            &format!("{}{} guest", line(&key, "mine"), guest.to_text()),
            60,
        );
        assert_eq!(keys.grant(&guest), None);
        assert!(keys.grant(&key).is_some());
        write(
            &path,
            &format!("{}{}", line(&key, "mine"), line(&guest, "guest listen")),
            120,
        );
        assert_eq!(keys.grant(&guest).unwrap().access, Access::Listen);
    }

    #[test]
    fn without_a_home_there_is_no_place_to_look_by_default() {
        assert_eq!(default_path_in(None, None), None);
        assert_eq!(default_path_in(Some("relative".into()), None), None);
        assert_eq!(
            default_path_in(None, Some("/home/me".into())),
            Some(PathBuf::from("/home/me/.config/hugin/authorized_keys"))
        );
        assert_eq!(
            default_path_in(Some("/etc/xdg".into()), Some("/home/me".into())),
            Some(PathBuf::from("/etc/xdg/hugin/authorized_keys"))
        );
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
