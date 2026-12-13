use crate::{HalfbandDecimator, Mixer, Resampler, Stage};
use num_complex::Complex32;
use thiserror::Error;

/// Fraction of the output Nyquist band that is kept flat and free of
/// aliases. Channel filters must stay inside it.
pub const USABLE: f64 = 0.8;

const DEFAULT_ATTENUATION_DB: f64 = 80.0;

#[derive(Debug, Clone, Copy, PartialEq, Error)]
pub enum DdcError {
    #[error("sample rates must be positive and finite (input {input} Hz, output {output} Hz)")]
    BadRate { input: f64, output: f64 },
    #[error("the output rate {output} Hz is above the input rate {input} Hz")]
    Upsampling { input: f64, output: f64 },
}

/// How a rate change is split into stages.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DdcPlan {
    pub input_rate: f64,
    pub output_rate: f64,
    /// Number of decimate-by-two stages.
    pub halfband_stages: usize,
    /// Rate after the half-band stages, in `output_rate..2·output_rate`.
    pub intermediate_rate: f64,
    /// Output over intermediate rate, or `None` if they are equal.
    pub resample_ratio: Option<f64>,
}

impl DdcPlan {
    pub fn new(input_rate: f64, output_rate: f64) -> Result<DdcPlan, DdcError> {
        let valid = |rate: f64| rate.is_finite() && rate > 0.0;
        if !valid(input_rate) || !valid(output_rate) {
            return Err(DdcError::BadRate {
                input: input_rate,
                output: output_rate,
            });
        }
        // Tolerates rounding in rates that are meant to be equal.
        let floor = output_rate * (1.0 - 1e-9);
        if input_rate < floor {
            return Err(DdcError::Upsampling {
                input: input_rate,
                output: output_rate,
            });
        }

        let mut halfband_stages = 0;
        let mut intermediate_rate = input_rate;
        while intermediate_rate / 2.0 >= floor {
            intermediate_rate /= 2.0;
            halfband_stages += 1;
        }

        let ratio = output_rate / intermediate_rate;
        let resample_ratio = if (ratio - 1.0).abs() < 1e-9 {
            None
        } else {
            Some(ratio.min(1.0))
        };
        Ok(DdcPlan {
            input_rate,
            output_rate,
            halfband_stages,
            intermediate_rate,
            resample_ratio,
        })
    }
}

/// Digital down-converter: shifts a channel at some offset in the wideband
/// input to 0 Hz and reduces the sample rate to the channel rate.
///
/// The chain is a mixer at the input rate, then decimate-by-two half-band
/// stages (short ones first, where the channel is a small fraction of the
/// rate), then an arbitrary resampler if the remaining ratio is not exactly
/// one. The middle `USABLE` of the output band is flat and alias-free; the
/// channel filter that follows must reject the rest.
#[derive(Debug, Clone)]
pub struct Ddc {
    plan: DdcPlan,
    offset_hz: f64,
    mixer: Mixer,
    halfbands: Vec<HalfbandDecimator<Complex32>>,
    resampler: Option<Resampler<Complex32>>,
    // Ping-pong buffers between stages.
    a: Vec<Complex32>,
    b: Vec<Complex32>,
}

impl Ddc {
    pub fn new(input_rate: f64, output_rate: f64) -> Result<Ddc, DdcError> {
        Self::with_attenuation(input_rate, output_rate, DEFAULT_ATTENUATION_DB)
    }

    /// `att_db` is the attenuation of anything that would alias into the
    /// usable band.
    pub fn with_attenuation(
        input_rate: f64,
        output_rate: f64,
        att_db: f64,
    ) -> Result<Ddc, DdcError> {
        let plan = DdcPlan::new(input_rate, output_rate)?;

        // Each stage only has to reject what would fold onto the usable band
        // of the final output, so its transition band runs from that band's
        // edge to its mirror image around the stage's output Nyquist.
        let protected = USABLE * output_rate / 2.0;
        let halfbands = (0..plan.halfband_stages)
            .map(|stage| {
                let stage_rate = input_rate / (1u64 << stage) as f64;
                let transition = (0.5 - 2.0 * protected / stage_rate).min(0.45);
                HalfbandDecimator::design(transition, att_db)
            })
            .collect();
        let resampler = plan
            .resample_ratio
            .map(|ratio| Resampler::new(ratio, att_db));

        Ok(Ddc {
            plan,
            offset_hz: 0.0,
            mixer: Mixer::new(0.0, input_rate),
            halfbands,
            resampler,
            a: Vec::new(),
            b: Vec::new(),
        })
    }

    pub fn plan(&self) -> &DdcPlan {
        &self.plan
    }

    /// Filter multiplications per second of signal, the usual measure of
    /// what a decimator costs. Each half-band stage counts the taps it
    /// really multiplies by, at its output rate; the resampler counts its
    /// two branches. The mixer is not included.
    pub fn mads(&self) -> f64 {
        let mut rate = self.plan.input_rate;
        let mut total = 0.0;
        for halfband in &self.halfbands {
            rate /= 2.0;
            total += halfband.multiplications() as f64 * rate;
        }
        if let Some(resampler) = &self.resampler {
            total += 2.0 * resampler.taps() as f64 * self.plan.output_rate;
        }
        total
    }

    /// The channel's centre relative to the centre of the input, in Hz.
    pub fn offset(&self) -> f64 {
        self.offset_hz
    }

    /// Retunes the channel. Phase-continuous, so it is click-free.
    pub fn set_offset(&mut self, offset_hz: f64) {
        self.offset_hz = offset_hz;
        self.mixer.set_shift(-offset_hz, self.plan.input_rate);
    }
}

impl Stage<Complex32, Complex32> for Ddc {
    fn process(&mut self, input: &[Complex32], out: &mut Vec<Complex32>) {
        self.a.clear();
        self.mixer.process(input, &mut self.a);
        for halfband in &mut self.halfbands {
            self.b.clear();
            halfband.process(&self.a, &mut self.b);
            std::mem::swap(&mut self.a, &mut self.b);
        }
        match &mut self.resampler {
            Some(resampler) => resampler.process(&self.a, out),
            None => out.extend_from_slice(&self.a),
        }
    }

    fn reset(&mut self) {
        self.mixer.reset();
        self.halfbands.iter_mut().for_each(Stage::reset);
        if let Some(resampler) = &mut self.resampler {
            resampler.reset();
        }
    }

    fn delay(&self) -> f64 {
        let mut delay = 0.0;
        let mut scale = 1.0;
        for halfband in &self.halfbands {
            delay += halfband.delay() * scale;
            scale *= 2.0;
        }
        if let Some(resampler) = &self.resampler {
            delay += resampler.delay() * scale;
        }
        delay
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{tone_amplitude, tones};

    const OUT_RATE: f64 = 12_000.0;
    const MEASURED: usize = 2048;

    #[test]
    fn many_short_stages_cost_far_less_than_one_long_one() {
        let ddc = Ddc::new(768_000.0, OUT_RATE).unwrap();
        assert_eq!(ddc.plan().halfband_stages, 6);
        // One filter doing the same would need a transition band from the
        // edge of the usable band to its mirror image, 2400 Hz wide at the
        // input rate, and be run once per output sample.
        // harris' rule of thumb for 80 dB: attenuation / 22 taps for each
        // time the transition band fits in the sample rate.
        let single_taps = (80.0 / 22.0 * 768_000.0 / 2400.0_f64).round();
        let single = single_taps * OUT_RATE;
        assert!(
            ddc.mads() < single / 3.0,
            "{} multiplications per second, against {single} for one stage",
            ddc.mads()
        );

        // And the equiripple stages cost no more than window designs.
        let protected = USABLE * OUT_RATE / 2.0;
        let mut rate = 768_000.0;
        let mut window = 0.0;
        for _ in 0..6 {
            let transition = (0.5 - 2.0 * protected / rate).min(0.45);
            let stage = HalfbandDecimator::<Complex32>::design_kaiser(transition, 80.0);
            rate /= 2.0;
            window += stage.multiplications() as f64 * rate;
        }
        assert!(ddc.mads() <= window, "{} against {window}", ddc.mads());
        println!(
            "768 kS/s to 12 kS/s: {:.2} M multiplications/s equiripple, {:.2} M Kaiser, {:.2} M single stage",
            ddc.mads() / 1e6,
            window / 1e6,
            single / 1e6
        );
    }

    /// Runs tones, given as offsets from the channel centre, through a DDC
    /// tuned `channel_offset` away from the input centre, and returns the
    /// settled part of the output.
    fn run(input_rate: f64, channel_offset: f64, relative_tones: &[(f64, f64)]) -> Vec<Complex32> {
        let mut ddc = Ddc::new(input_rate, OUT_RATE).unwrap();
        ddc.set_offset(channel_offset);

        let settle = (ddc.delay() * OUT_RATE / input_rate).ceil() as usize * 2 + 64;
        let n_in = ((settle + MEASURED + 8) as f64 * input_rate / OUT_RATE).ceil() as usize;
        let absolute: Vec<(f64, f64)> = relative_tones
            .iter()
            .map(|&(f, a)| (channel_offset + f, a))
            .collect();
        let input = tones(&absolute, input_rate, n_in);

        let mut out = Vec::new();
        for block in input.chunks(65_536) {
            ddc.process(block, &mut out);
        }
        assert!(out.len() >= settle + MEASURED, "only {} outputs", out.len());
        out[out.len() - MEASURED..].to_vec()
    }

    fn db(amplitude: f64) -> f64 {
        20.0 * amplitude.max(1e-12).log10()
    }

    #[test]
    fn plans() {
        let plan = DdcPlan::new(768_000.0, 12_000.0).unwrap();
        assert_eq!(plan.halfband_stages, 6);
        assert_eq!(plan.resample_ratio, None);

        let plan = DdcPlan::new(10e6, 12_000.0).unwrap();
        assert_eq!(plan.halfband_stages, 9);
        assert_eq!(plan.intermediate_rate, 19_531.25);
        assert!((plan.resample_ratio.unwrap() - 0.6144).abs() < 1e-12);

        let plan = DdcPlan::new(20e6, 12_000.0).unwrap();
        assert_eq!(plan.halfband_stages, 10);
        assert_eq!(plan.intermediate_rate, 19_531.25);

        let plan = DdcPlan::new(48_000.0, 48_000.0).unwrap();
        assert_eq!((plan.halfband_stages, plan.resample_ratio), (0, None));

        let plan = DdcPlan::new(768_000.0, 24_000.0).unwrap();
        assert_eq!((plan.halfband_stages, plan.resample_ratio), (5, None));

        assert!(matches!(
            DdcPlan::new(12_000.0, 48_000.0),
            Err(DdcError::Upsampling { .. })
        ));
        assert!(matches!(
            DdcPlan::new(0.0, 48_000.0),
            Err(DdcError::BadRate { .. })
        ));
        assert!(matches!(
            DdcPlan::new(f64::NAN, 48_000.0),
            Err(DdcError::BadRate { .. })
        ));
    }

    #[test]
    fn early_stages_are_short() {
        let ddc = Ddc::new(20e6, OUT_RATE).unwrap();
        let lengths: Vec<usize> = ddc.halfbands.iter().map(HalfbandDecimator::len).collect();
        assert_eq!(lengths.len(), 10);
        assert!(lengths[0] <= 15, "first stage has {} taps", lengths[0]);
        assert!(
            lengths.windows(2).all(|w| w[0] <= w[1]),
            "lengths {lengths:?} are not tapered"
        );
    }

    /// Tones inside the usable band come out at the right frequency and at
    /// unchanged level.
    fn check_passband(input_rate: f64, channel_offset: f64) {
        let wanted = [(1000.0, 0.3), (-3300.0, 0.3), (4700.0, 0.3)];
        let out = run(input_rate, channel_offset, &wanted);
        for (freq, amplitude) in wanted {
            let level = db(tone_amplitude(&out, OUT_RATE, freq) / amplitude);
            assert!(
                level.abs() < 0.05,
                "{input_rate} Hz input: tone at {freq} Hz came out at {level:.3} dB"
            );
        }
    }

    /// Tones at frequencies that fold onto the usable band are rejected.
    fn check_aliases(input_rate: f64, channel_offset: f64) {
        let plan = DdcPlan::new(input_rate, OUT_RATE).unwrap();
        let fold = plan.intermediate_rate;
        let max_zone = (input_rate / fold / 2.0) as i64 - 1;

        // (offset from the channel centre, frequency it would fold onto)
        let mut cases: Vec<(f64, f64)> = Vec::new();
        let zones = [
            1,
            -1,
            2,
            3,
            -5,
            8,
            max_zone / 2,
            -(max_zone / 2) - 1,
            max_zone,
            -max_zone,
        ];
        for (i, zone) in zones.into_iter().filter(|&z| z != 0).enumerate() {
            // Folds through the half-band stages.
            let lands_on = -4500.0 + 900.0 * i as f64;
            cases.push((zone as f64 * fold + lands_on, lands_on));
        }
        if plan.resample_ratio.is_some() {
            // Folds through the resampler: present at the intermediate rate
            // above the resampler's stopband edge.
            for at_intermediate in [8200.0, -9300.0] {
                if f64::abs(at_intermediate) < fold / 2.0 {
                    let lands_on = at_intermediate - OUT_RATE * f64::signum(at_intermediate);
                    cases.push((at_intermediate, lands_on));
                }
            }
        }

        let amplitude = 1.0 / cases.len() as f64;
        let input: Vec<(f64, f64)> = cases.iter().map(|&(f, _)| (f, amplitude)).collect();
        let out = run(input_rate, channel_offset, &input);
        for (freq, lands_on) in cases {
            let level = db(tone_amplitude(&out, OUT_RATE, lands_on) / amplitude);
            assert!(
                level < -75.0,
                "{input_rate} Hz input: tone at {freq:+} Hz folded onto {lands_on} Hz at {level:.1} dB"
            );
        }
    }

    #[test]
    fn airspy_hf_rate_passband() {
        check_passband(768_000.0, 150_000.0);
    }

    #[test]
    fn airspy_hf_rate_aliases() {
        check_aliases(768_000.0, 150_000.0);
    }

    #[test]
    fn ten_megasamples_passband() {
        check_passband(10e6, -3_100_000.0);
    }

    #[test]
    fn ten_megasamples_aliases() {
        check_aliases(10e6, -3_100_000.0);
    }

    #[test]
    fn twenty_megasamples_passband() {
        check_passband(20e6, 7_654_321.0);
    }

    #[test]
    fn twenty_megasamples_aliases() {
        check_aliases(20e6, 7_654_321.0);
    }

    #[test]
    fn retune_moves_the_channel() {
        let mut ddc = Ddc::new(768_000.0, OUT_RATE).unwrap();
        let input = tones(&[(100_000.0, 1.0)], 768_000.0, 768_000);

        ddc.set_offset(99_000.0);
        let mut out = Vec::new();
        ddc.process(&input[..384_000], &mut out);
        let first = db(tone_amplitude(
            &out[out.len() - MEASURED..],
            OUT_RATE,
            1000.0,
        ));
        assert!(
            first.abs() < 0.05,
            "before the retune: {first:.3} dB at +1 kHz"
        );

        ddc.set_offset(102_000.0);
        out.clear();
        ddc.process(&input[384_000..], &mut out);
        let second = db(tone_amplitude(
            &out[out.len() - MEASURED..],
            OUT_RATE,
            -2000.0,
        ));
        assert!(
            second.abs() < 0.05,
            "after the retune: {second:.3} dB at -2 kHz"
        );
    }

    #[test]
    fn block_size_does_not_change_the_output() {
        let input = tones(&[(151_000.0, 0.5), (148_000.0, 0.5)], 10e6, 600_000);
        let mut whole = Vec::new();
        let mut ddc = Ddc::new(10e6, OUT_RATE).unwrap();
        ddc.set_offset(150_000.0);
        ddc.process(&input, &mut whole);

        for chunk in [4096, 65_536, 99_999] {
            let mut ddc = Ddc::new(10e6, OUT_RATE).unwrap();
            ddc.set_offset(150_000.0);
            let mut pieces = Vec::new();
            for block in input.chunks(chunk) {
                ddc.process(block, &mut pieces);
            }
            assert_eq!(pieces, whole, "chunk size {chunk}");
        }
    }
}
