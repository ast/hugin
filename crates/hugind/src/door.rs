use anyhow::{Context, Result};
use hugin_net::{Admission, AuthorizedKeys};
use std::path::PathBuf;
use std::sync::Arc;
use tracing::{info, warn};

/// Whom the command line says the network listeners let in.
pub(crate) struct Door {
    pub(crate) allow_anyone: bool,
    /// The file of keys, if not the user's usual one.
    pub(crate) authorized_keys: Option<PathBuf>,
}

impl Door {
    pub(crate) fn admission(&self) -> Result<Arc<Admission>> {
        if self.allow_anyone {
            warn!("--allow-anyone: whoever reaches the port controls this engine");
            return Ok(Arc::new(Admission::Anyone));
        }
        let path = self
            .authorized_keys
            .clone()
            .or_else(AuthorizedKeys::default_path)
            .context(
                "no home directory to look for authorized_keys in: \
                 say who is let in with --authorized-keys FILE",
            )?;
        let keys = AuthorizedKeys::load(&path)?;
        info!(file = %path.display(), "clients are let in by the keys in this file");
        Ok(Arc::new(Admission::Listed(keys)))
    }
}
