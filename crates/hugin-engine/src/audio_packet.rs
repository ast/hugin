use hugin_types::StreamTime;

/// 20 ms of a channel's audio: 960 mono samples at 48 kHz.
#[derive(Debug, Clone, PartialEq)]
pub struct AudioPacket {
    pub t: StreamTime,
    /// The first packet after a gap; the audio does not continue the
    /// previous packet's.
    pub discontinuity: bool,
    /// The level of the signal the audio was made from, after the
    /// channel filter and before gain control, in dBFS; `None` if the
    /// demodulator does not tell.
    pub level_dbfs: Option<f32>,
    pub samples: Vec<f32>,
}

impl AudioPacket {
    pub const SAMPLE_RATE: u32 = 48_000;
    pub const SAMPLES: usize = 960;
    pub const DURATION_US: u64 = 20_000;
}
