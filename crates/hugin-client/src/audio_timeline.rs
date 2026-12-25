use crate::AudioDecoder;
use hugin_types::StreamTime;

/// Puts audio packets where they belong in time, by the stream time each
/// carries, and fills the place of those that did not come.
///
/// Over a network a packet may be lost, come twice or come after its
/// successor. Played as they arrive, every loss would shorten the sound
/// by 20 ms and every straggler would be heard out of place.
#[derive(Debug, Default)]
pub struct AudioTimeline {
    /// The stream time of the packet that follows the last one played.
    next: Option<u64>,
    concealed: u64,
    late: u64,
}

impl AudioTimeline {
    /// Every packet is 20 ms.
    const PACKET_US: i64 = 20_000;

    /// A hole of up to this many packets is filled in by the decoder.
    /// A longer one is silence that no guess improves on: the stream is
    /// begun again, and the cushion before the sound card takes the hole.
    const MAX_CONCEALED: i64 = 5;

    /// A packet this many packets before its time is no straggler but
    /// the start of a stream that began again.
    const RESTART: i64 = 50;

    pub fn new() -> AudioTimeline {
        AudioTimeline::default()
    }

    /// Takes a packet stamped `t` and appends to `out` what is to be
    /// played for it: nothing if its place is already past, else what
    /// was missed before it, made up, and the packet itself.
    /// `discontinuity` is the engine's mark that the stream has a hole of
    /// its own before this packet.
    pub fn push(
        &mut self,
        t: StreamTime,
        discontinuity: bool,
        payload: &[u8],
        decoder: &mut AudioDecoder,
        out: &mut Vec<f32>,
    ) {
        let t = t.as_micros();
        let missing = match self.next {
            Some(next) if !discontinuity => {
                let ahead = t as i64 - next as i64;
                // Stream time is rounded to the microsecond.
                (ahead + Self::PACKET_US / 2).div_euclid(Self::PACKET_US)
            }
            // The first packet, or one the engine says follows a hole.
            _ => i64::MAX,
        };
        if (-Self::RESTART..0).contains(&missing) {
            self.late += 1;
            return;
        }
        if !(0..=Self::MAX_CONCEALED).contains(&missing) {
            decoder.reset();
        } else if missing > 0 {
            for _ in 1..missing {
                decoder.conceal(out);
            }
            // The packet just before this one is the one this packet may
            // know something about.
            decoder.recover(payload, out);
            self.concealed += missing as u64;
        }
        decoder.decode(payload, out);
        self.next = Some(t + Self::PACKET_US as u64);
    }

    /// Packets whose place was filled in because they had not come.
    pub fn concealed(&self) -> u64 {
        self.concealed
    }

    /// Packets that came after their place was past, and were not played.
    pub fn late(&self) -> u64 {
        self.late
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hugin_proto::AudioCodec;

    /// One packet of PCM: 20 ms.
    const PACKET: usize = 960;
    const STEP: u64 = 20_000;

    fn pcm(value: f32) -> Vec<u8> {
        let sample = ((value * i16::MAX as f32) as i16).to_le_bytes();
        sample.repeat(PACKET)
    }

    struct Player {
        timeline: AudioTimeline,
        decoder: AudioDecoder,
        out: Vec<f32>,
    }

    impl Player {
        fn new() -> Player {
            Player {
                timeline: AudioTimeline::new(),
                decoder: AudioDecoder::new(AudioCodec::Pcm16).unwrap(),
                out: Vec::new(),
            }
        }

        /// Takes packet number `n` and returns how many samples came out.
        fn packet(&mut self, n: u64, discontinuity: bool) -> usize {
            self.out.clear();
            self.timeline.push(
                StreamTime(1_000_000 + n * STEP),
                discontinuity,
                &pcm(0.5),
                &mut self.decoder,
                &mut self.out,
            );
            self.out.len()
        }
    }

    #[test]
    fn packets_in_order_are_played_as_they_are() {
        let mut player = Player::new();
        for n in 0..5 {
            assert_eq!(player.packet(n, false), PACKET);
        }
        assert_eq!(player.timeline.concealed(), 0);
    }

    #[test]
    fn a_missing_packet_is_filled_in() {
        let mut player = Player::new();
        player.packet(0, false);
        // Packet 1 never came: its 20 ms are made up, then 2 is played.
        assert_eq!(player.packet(2, false), 2 * PACKET);
        assert_eq!(player.timeline.concealed(), 1);
        assert_eq!(player.packet(3, false), PACKET);
    }

    #[test]
    fn a_few_missing_packets_are_filled_in_and_many_are_not() {
        let mut player = Player::new();
        player.packet(0, false);
        assert_eq!(player.packet(4, false), 4 * PACKET);
        assert_eq!(player.timeline.concealed(), 3);
        // A second of nothing is not papered over: the stream begins
        // again, and the cushion takes the hole.
        assert_eq!(player.packet(55, false), PACKET);
        assert_eq!(player.timeline.concealed(), 3);
    }

    #[test]
    fn a_packet_that_comes_too_late_is_not_played() {
        let mut player = Player::new();
        player.packet(0, false);
        player.packet(2, false);
        // 1 arrives after its place was filled, and 2 a second time.
        assert_eq!(player.packet(1, false), 0);
        assert_eq!(player.packet(2, false), 0);
        assert_eq!(player.timeline.late(), 2);
        assert_eq!(player.packet(3, false), PACKET);
    }

    #[test]
    fn a_new_stream_is_begun_where_the_engine_says_so() {
        let mut player = Player::new();
        player.packet(10, false);
        // Marked as following a hole in the engine itself, and earlier
        // on the clock than the last: played, with nothing made up.
        assert_eq!(player.packet(3, true), PACKET);
        assert_eq!(player.packet(4, false), PACKET);
        assert_eq!(player.timeline.concealed(), 0);
        assert_eq!(player.timeline.late(), 0);
    }

    #[test]
    fn a_microsecond_off_is_still_the_next_packet() {
        let mut player = Player::new();
        let mut out = Vec::new();
        for (n, off) in [(0u64, 0i64), (1, -1), (2, 1), (3, 0)] {
            out.clear();
            let t = (1_000_000 + n * STEP) as i64 + off;
            player.timeline.push(
                StreamTime(t as u64),
                false,
                &pcm(0.1),
                &mut player.decoder,
                &mut out,
            );
            assert_eq!(out.len(), PACKET, "packet {n}");
        }
    }
}
