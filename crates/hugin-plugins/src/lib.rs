//! The plugins compiled into this build of Hugin. Adding a plugin crate
//! means adding one line to `registry`.

use hugin_plugin_api::Registry;

pub fn registry() -> Registry {
    let mut registry = Registry::new();
    hugin_demod::register(&mut registry);
    registry
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn analogue_demodulators_are_registered() {
        let registry = registry();
        let ids: Vec<&str> = registry.demods().map(|info| info.id).collect();
        assert_eq!(
            ids,
            [
                "hugin.demod.am",
                "hugin.demod.usb",
                "hugin.demod.lsb",
                "hugin.demod.cw"
            ]
        );

        for info in registry.demods() {
            let demod = (registry.demod(info.id).unwrap().create)();
            assert_eq!(48_000 % demod.audio_rate(), 0, "{} audio rate", info.id);
            let (lo, hi) = demod.passband();
            assert!(lo < hi);
        }
        assert!(registry.demod("hugin.demod.fm").is_none());
    }
}
