use crate::{Signal, SignalKind};

/// The signals on the simulated band.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Scene {
    pub signals: Vec<Signal>,
    /// Noise power per sample relative to full scale, or `None` for none.
    pub noise_dbfs: Option<f64>,
}

impl Scene {
    /// Centre frequency the default scene is laid out around.
    pub const DEFAULT_CENTER_HZ: f64 = 7_100_000.0;

    /// A 40 m band with one signal of each kind, all within ±300 kHz of
    /// `DEFAULT_CENTER_HZ`.
    pub fn forty_metres() -> Scene {
        let two_tone = vec![700.0, 1900.0];
        Scene {
            signals: vec![
                Signal {
                    freq_hz: 7_030_000.0,
                    level_dbfs: -40.0,
                    kind: SignalKind::Cw {
                        wpm: 20.0,
                        text: "CQ CQ DE HUGIN".into(),
                    },
                },
                Signal {
                    freq_hz: 7_050_000.0,
                    level_dbfs: -60.0,
                    kind: SignalKind::Carrier,
                },
                Signal {
                    freq_hz: 7_120_000.0,
                    level_dbfs: -45.0,
                    kind: SignalKind::Lsb {
                        tones_hz: two_tone.clone(),
                    },
                },
                Signal {
                    freq_hz: 7_180_000.0,
                    level_dbfs: -45.0,
                    kind: SignalKind::Usb { tones_hz: two_tone },
                },
                Signal {
                    freq_hz: 7_200_000.0,
                    level_dbfs: -30.0,
                    kind: SignalKind::Am {
                        tone_hz: 1000.0,
                        depth: 0.8,
                    },
                },
                Signal {
                    freq_hz: 7_300_000.0,
                    level_dbfs: -35.0,
                    kind: SignalKind::Am {
                        tone_hz: 400.0,
                        depth: 0.5,
                    },
                },
            ],
            noise_dbfs: Some(-110.0),
        }
    }
}
