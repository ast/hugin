/// The strongest level of the audio packets since one was last told to
/// the interface.
#[derive(Debug, Default)]
pub(super) struct PeakLevel {
    strongest: Option<f32>,
    packets: u32,
}

impl PeakLevel {
    /// Audio packets to a level told: a tenth of a second.
    const EVERY: u32 = 5;

    /// Takes the level a packet carries, if it carries one. Returns the
    /// level to tell when it is time to tell one.
    pub fn packet(&mut self, dbfs: Option<f32>) -> Option<f32> {
        if let Some(dbfs) = dbfs {
            self.strongest = Some(self.strongest.map_or(dbfs, |level| level.max(dbfs)));
        }
        self.packets += 1;
        if self.packets < Self::EVERY {
            return None;
        }
        self.packets = 0;
        self.strongest.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_strongest_of_five_packets_is_told() {
        let mut peak = PeakLevel::default();
        let told: Vec<Option<f32>> = [-40.0, -12.0, -30.0, -50.0, -20.0, -60.0]
            .into_iter()
            .map(|dbfs| peak.packet(Some(dbfs)))
            .collect();
        assert_eq!(told, [None, None, None, None, Some(-12.0), None]);
    }

    #[test]
    fn packets_without_a_level_tell_none() {
        let mut peak = PeakLevel::default();
        assert!((0..10).all(|_| peak.packet(None).is_none()));
    }
}
