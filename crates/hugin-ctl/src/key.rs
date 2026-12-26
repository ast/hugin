//! `hugin-ctl key`: the key this user's clients show to engines.

use anyhow::{Context, Result};
use clap::Subcommand;
use hugin_net::Identity;
use std::path::{Path, PathBuf};

#[derive(Debug, Subcommand)]
pub enum KeyAction {
    /// Print the public half of the key, as the line an engine wants in
    /// its file of authorised keys, and its fingerprint. The key is made
    /// if there is none yet.
    Show {
        /// Another key file than this user's: an engine's, to compare
        /// its fingerprint with the one a client is shown.
        #[arg(long, value_name = "FILE")]
        file: Option<PathBuf>,
    },
}

pub fn run(action: KeyAction) -> Result<()> {
    match action {
        KeyAction::Show { file } => {
            let path = file
                .or_else(Identity::default_path)
                .context("no home directory to keep a key in: name one with --file")?;
            let (line, fingerprint) = show(&path, &owner())?;
            println!("{line}");
            eprintln!("fingerprint: {fingerprint}");
            eprintln!("key file:    {}", path.display());
        }
    }
    Ok(())
}

/// The line for a file of authorised keys, and the fingerprint.
fn show(path: &Path, owner: &str) -> Result<(String, String)> {
    let key = Identity::load_or_create(path)?.public_key();
    Ok((
        format!("{} {owner}", key.to_text()),
        key.fingerprint().to_string(),
    ))
}

/// Whose key it is, for the reader of the engine's list: `user@machine`.
fn owner() -> String {
    let user = std::env::var("USER").unwrap_or_else(|_| "user".to_string());
    let host = nix::unistd::gethostname()
        .ok()
        .and_then(|name| name.into_string().ok())
        .unwrap_or_else(|| "machine".to_string());
    format!("{user}@{host}").replace(char::is_whitespace, "-")
}

#[cfg(test)]
mod tests {
    use super::*;
    use hugin_net::{AuthorizedKeys, PublicKey};

    #[test]
    fn what_is_shown_is_a_line_an_engine_takes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("identity.key");
        let (line, fingerprint) = show(&path, "me@here").unwrap();
        let key = Identity::load_or_create(&path).unwrap().public_key();
        assert_eq!(fingerprint, key.fingerprint().to_string());

        let list = dir.path().join("authorized_keys");
        std::fs::write(&list, format!("{line}\n")).unwrap();
        let grant = AuthorizedKeys::load(&list).unwrap().grant(&key).unwrap();
        assert_eq!(grant.name, "me@here");
        assert_eq!(
            AuthorizedKeys::load(&list)
                .unwrap()
                .grant(&PublicKey([0; 32])),
            None
        );
    }
}
