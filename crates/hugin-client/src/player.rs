use crate::{AudioDecoder, AudioSink, AudioTimeline, JitterMeter};
use hugin_proto::{AudioCodec, MediaHeader};
use std::time::Instant;

/// Plays the audio of one subscription: decodes each packet, puts it in
/// its place in time and hands it to the sound card, and keeps the
/// cushion before the card as long as the packets' unevenness asks for.
pub struct Player {
    decoder: AudioDecoder,
    sink: AudioSink,
    timeline: AudioTimeline,
    meter: JitterMeter,
    cushion_ms: u32,
    packets: u32,
    samples: Vec<f32>,
}

impl Player {
    /// Packets between looks at the cushion: a second.
    const CUSHION_EVERY: u32 = 50;

    /// The cushion is left alone unless it would change by this much.
    const CUSHION_STEP_MS: u32 = 10;

    pub fn new(codec: AudioCodec, sink: AudioSink) -> Result<Player, String> {
        Ok(Player {
            decoder: AudioDecoder::new(codec)?,
            sink,
            timeline: AudioTimeline::new(),
            meter: JitterMeter::new(),
            cushion_ms: *JitterMeter::CUSHION_MS.start(),
            packets: 0,
            samples: Vec::new(),
        })
    }

    /// A stream begins that owes nothing to the one before it: on a new
    /// connection, or a new subscription. What was learnt of the link's
    /// unevenness is kept.
    pub fn restart(&mut self) {
        self.decoder.reset();
        self.timeline = AudioTimeline::new();
    }

    /// Takes an audio packet as it arrives.
    pub fn packet(&mut self, header: &MediaHeader, payload: &[u8]) {
        let hole = header.flags & MediaHeader::FLAG_DISCONTINUITY != 0;
        self.meter.packet(header.t, Instant::now());
        self.samples.clear();
        self.timeline.push(
            header.t,
            hole,
            payload,
            &mut self.decoder,
            &mut self.samples,
        );
        self.sink.push(&self.samples);
        // More in hand when packets come unevenly, less when they do not.
        self.packets += 1;
        if self.packets.is_multiple_of(Self::CUSHION_EVERY)
            && self.meter.cushion_ms().abs_diff(self.cushion_ms) >= Self::CUSHION_STEP_MS
        {
            self.cushion_ms = self.meter.cushion_ms();
            self.sink.set_cushion_ms(self.cushion_ms);
        }
    }

    pub fn sink(&self) -> &AudioSink {
        &self.sink
    }

    /// What was made up and what came too late.
    pub fn timeline(&self) -> &AudioTimeline {
        &self.timeline
    }

    /// How evenly the packets come.
    pub fn meter(&self) -> &JitterMeter {
        &self.meter
    }

    /// The cushion before the sound card, in milliseconds.
    pub fn cushion_ms(&self) -> u32 {
        self.cushion_ms
    }
}
