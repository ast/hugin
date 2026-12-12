use crate::{DemodEntry, DemodInfo, Demodulator};

/// Everything the plugins built into an engine provide.
#[derive(Default, Clone)]
pub struct Registry {
    demods: Vec<DemodEntry>,
}

impl Registry {
    pub fn new() -> Registry {
        Registry::default()
    }

    pub fn register_demod(&mut self, info: DemodInfo, create: fn() -> Box<dyn Demodulator>) {
        assert!(
            self.demod(info.id).is_none(),
            "demodulator '{}' is registered twice",
            info.id
        );
        self.demods.push(DemodEntry { info, create });
    }

    /// In order of registration.
    pub fn demods(&self) -> impl Iterator<Item = &DemodInfo> {
        self.demods.iter().map(|entry| &entry.info)
    }

    pub fn demod(&self, id: &str) -> Option<&DemodEntry> {
        self.demods.iter().find(|entry| entry.info.id == id)
    }
}
