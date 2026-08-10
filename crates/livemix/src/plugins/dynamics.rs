//! The machinery a compressor and an expander share.
//!
//! Both are the same processor with a different static curve: follow a level,
//! ask the curve what that level should come out as, and apply the difference.
//! Keeping that in one place is what guarantees the two behave identically
//! everywhere they are meant to: detector sourcing, stereo linking, the shape
//! of the attack and release, what gets reported to the visualization.
//!
//! The gain is computed for the whole block before any of it is applied. That
//! costs one extra pass and buys two things: the detector can read the audio
//! input without the borrow ever overlapping the write, and a sidechain send,
//! when one is eventually routed, slots in as just a different place to read
//! from.

use api::MAX_CHANNELS;
use dsp::{Detector, EnvelopeFollower};

use super::{Aux, Blocks, Control, Ctx, Levels, Signal};

/// The static curve a dynamics plugin follows: what level an input level should
/// come out as, both in decibels.
#[derive(Debug, Clone, Copy)]
pub(super) enum Curve {
    Compressor {
        threshold: f32,
        ratio: f32,
        knee: f32,
    },
    Expander {
        threshold: f32,
        ratio: f32,
        knee: f32,
        range: f32,
    },
}

impl Curve {
    #[inline]
    fn out_db(self, input_db: f32) -> f32 {
        match self {
            Curve::Compressor {
                threshold,
                ratio,
                knee,
            } => dsp::compressor_out_db(input_db, threshold, ratio, knee),
            Curve::Expander {
                threshold,
                ratio,
                knee,
                range,
            } => dsp::expander_out_db(input_db, threshold, ratio, knee, range),
        }
    }

    /// The level at which the curve starts doing something, which is also what
    /// a hold time counts from.
    #[inline]
    fn threshold(self) -> f32 {
        match self {
            Curve::Compressor { threshold, .. } | Curve::Expander { threshold, .. } => threshold,
        }
    }
}

/// Everything decoded from a dynamics plugin's parameters.
#[derive(Debug, Clone, Copy)]
pub(super) struct Config {
    pub(super) curve: Curve,
    /// One-pole coefficient for a rising level.
    pub(super) attack: f32,
    /// One-pole coefficient for a falling one.
    pub(super) release: f32,
    /// How long the curve is held open after the level last crossed the
    /// threshold, in samples. Zero for a compressor, which has no such notion.
    pub(super) hold: u32,
    /// Applied after the curve, as a linear amplitude.
    pub(super) makeup: f32,
    pub(super) detector: Detector,
    /// Whether both channels share one detector, so a stereo image is not
    /// pulled sideways by whichever side happens to be louder.
    pub(super) linked: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            curve: Curve::Compressor {
                threshold: 0.0,
                ratio: 1.0,
                knee: 0.0,
            },
            attack: 0.0,
            release: 0.0,
            hold: 0,
            makeup: 1.0,
            detector: Detector::Peak,
            linked: true,
        }
    }
}

/// The running state of a dynamics processor.
pub(super) struct Shaper {
    /// One follower per detector channel. Only the first is used when linked.
    followers: [EnvelopeFollower; MAX_CHANNELS],
    /// Samples of hold remaining, per detector channel.
    hold: [u32; MAX_CHANNELS],
    /// The gain to apply, per sample, per detector channel. Reused across
    /// cycles; only a change in block size ever resizes it, exactly as the
    /// mixer's own accumulators do.
    gain: [Vec<f32>; MAX_CHANNELS],
}

impl Default for Shaper {
    fn default() -> Self {
        Self {
            followers: [EnvelopeFollower::default(); MAX_CHANNELS],
            hold: [0; MAX_CHANNELS],
            // A graph quantum cannot exceed this size. Reserving here keeps a
            // first block, and every later block-size change within the graph's
            // contract, from asking the allocator for memory on the audio
            // thread.
            gain: std::array::from_fn(|_| Vec::with_capacity(crate::MAX_BLOCK_FRAMES)),
        }
    }
}

impl Shaper {
    /// Forget the levels and any hold in progress.
    pub(super) fn reset(&mut self) {
        for follower in &mut self.followers {
            follower.reset();
        }

        self.hold = [0; MAX_CHANNELS];
    }

    /// Compute and apply the gain for one block, reporting the operating point.
    pub(super) fn process(
        &mut self,
        config: &Config,
        audio: &mut Blocks<'_>,
        aux: &Aux<'_>,
        ctx: &Ctx,
        levels: &mut Levels,
    ) {
        let channels = audio.channels().min(MAX_CHANNELS);

        if channels == 0 || ctx.frames == 0 {
            return;
        }

        // Linked detection produces one gain for everything, so only the first
        // slot is filled and every channel reads it.
        let detector_channels = if config.linked { 1 } else { channels };

        for gain in self.gain.iter_mut().take(detector_channels) {
            // Every element is overwritten below. In particular, do not clear
            // first: that made `resize` fill the entire block with values that
            // were immediately discarded on every cycle.
            gain.resize(ctx.frames, 1.0);
        }

        // A patched send is a control signal and is read as one; with nothing
        // patched the plugin detects off its own audio input, which is what
        // makes the sidechain optional rather than required.
        //
        // Stereo linking is selected here rather than inside `compute`'s
        // sample loop. The closures are monomorphized, so the common linked and
        // unlinked paths contain no invariant branch per sample.
        let (peak_input_db, peak_output_db) = match (aux.get(dsp::INPUT_SIDECHAIN), config.linked) {
            (Control::External(signal), true) => {
                self.compute(config, detector_channels, |_channel, index| {
                    let mut peak = 0.0f32;

                    for channel in 0..MAX_CHANNELS {
                        peak = peak.max(sample_of(&signal, channel, index).abs());
                    }

                    peak
                })
            }
            (Control::External(signal), false) => {
                self.compute(config, detector_channels, |channel, index| {
                    sample_of(&signal, channel, index)
                })
            }
            (Control::Internal, true) => {
                self.compute(config, detector_channels, |_channel, index| {
                    let mut peak = 0.0f32;

                    for channel in 0..MAX_CHANNELS {
                        let sample = audio
                            .get(channel)
                            .and_then(|block| block.get(index))
                            .copied()
                            .unwrap_or(0.0);

                        peak = peak.max(sample.abs());
                    }

                    peak
                })
            }
            (Control::Internal, false) => {
                self.compute(config, detector_channels, |channel, index| {
                    audio
                        .get(channel)
                        .and_then(|block| block.get(index))
                        .copied()
                        .unwrap_or(0.0)
                })
            }
        };

        // Where the plugin is sitting on its curve, which is a function of the
        // detector and so says nothing about the audio when a key is routed.
        levels.set_operating(peak_input_db, peak_output_db);

        // The audio itself is measured on the way past, in the same pass that
        // applies the gain: a sidechained plugin's `in` and `out` meters are
        // about the signal being processed, not about the signal deciding how
        // hard to process it.
        //
        // Still two loops rather than one taking a makeup of `1.0`: unity is the
        // overwhelmingly common case, and the branch is hoisted out of the
        // sample loop here exactly as the detector's is above.
        let mut audio_in = 0.0f32;
        let mut audio_out = 0.0f32;

        if config.makeup == 1.0 {
            for channel in 0..channels {
                let source = if config.linked { 0 } else { channel };

                let Some(gain) = self.gain.get(source) else {
                    continue;
                };

                let Some(block) = audio.get_mut(channel) else {
                    continue;
                };

                for (sample, gain) in block.iter_mut().zip(gain.iter()) {
                    audio_in = audio_in.max(sample.abs());
                    *sample *= *gain;
                    audio_out = audio_out.max(sample.abs());
                }
            }
        } else {
            for channel in 0..channels {
                let source = if config.linked { 0 } else { channel };

                let Some(gain) = self.gain.get(source) else {
                    continue;
                };

                let Some(block) = audio.get_mut(channel) else {
                    continue;
                };

                for (sample, gain) in block.iter_mut().zip(gain.iter()) {
                    audio_in = audio_in.max(sample.abs());
                    *sample *= *gain * config.makeup;
                    audio_out = audio_out.max(sample.abs());
                }
            }
        }

        levels.set(dsp::to_db(audio_in), dsp::to_db(audio_out));
    }

    /// Fill the gain arrays from the detector, returning the operating point at
    /// the block's loudest moment.
    ///
    /// The peak is reported rather than the last sample: at a UI frame rate of
    /// several blocks, the last sample of each is arbitrary, and the point drawn
    /// on the transfer curve would jitter instead of tracking the programme.
    fn compute(
        &mut self,
        config: &Config,
        detector_channels: usize,
        mut detect: impl FnMut(usize, usize) -> f32,
    ) -> (f32, f32) {
        let curve = PreparedCurve::new(config.curve);
        let mut peak = Peak::new();

        if config.hold == 0 {
            for channel in 0..detector_channels {
                let Some(gain) = self.gain.get_mut(channel) else {
                    continue;
                };

                let follower = &mut self.followers[channel];

                for (index, gain) in gain.iter_mut().enumerate() {
                    let sample = detect(channel, index);
                    let level =
                        follower.process(sample, config.detector, config.attack, config.release);

                    *gain = curve.gain(level, None, &mut peak);
                }
            }
        } else {
            let threshold = Threshold::new(config.curve.threshold());

            for channel in 0..detector_channels {
                let Some(gain) = self.gain.get_mut(channel) else {
                    continue;
                };

                let follower = &mut self.followers[channel];
                let hold = &mut self.hold[channel];

                for (index, gain) in gain.iter_mut().enumerate() {
                    let sample = detect(channel, index);
                    let level =
                        follower.process(sample, config.detector, config.attack, config.release);
                    let mut input_db = None;

                    let held_open = if threshold.is_at_or_above(level, &mut input_db) {
                        *hold = config.hold;
                        false
                    } else if *hold > 0 {
                        *hold -= 1;
                        // Held open: the curve is ignored for as long as the
                        // hold lasts, so a gate does not chatter on a signal
                        // hovering at its threshold.
                        true
                    } else {
                        false
                    };

                    *gain = if held_open {
                        peak.observe_unity(level);
                        1.0
                    } else {
                        curve.gain(level, input_db, &mut peak)
                    };
                }
            }
        }

        peak.finish()
    }
}

/// Decibel comparisons and their inverse are only exact over the reals. Keep a
/// narrow strip around every boundary on the original dB path so floating-point
/// rounding can never move a sample to the wrong side merely because the fast
/// path compared its linear amplitude instead.
const FAST_PATH_GUARD_DB: f32 = 0.001;

/// The part of a static curve known to produce exactly unity gain without
/// evaluating either logarithm or power per sample.
#[derive(Debug, Clone, Copy)]
enum UnityRegion {
    None,
    All,
    Below(f32),
    Above(f32),
}

impl UnityRegion {
    #[inline]
    fn contains(self, level: f32) -> bool {
        match self {
            UnityRegion::None => false,
            UnityRegion::All => true,
            UnityRegion::Below(limit) => level < limit,
            UnityRegion::Above(limit) => level > limit,
        }
    }
}

/// A curve together with the conservative linear boundary of its identity
/// region. Preparing it once per block replaces the usual log/curve/pow trio
/// with a comparison for samples on the unaffected side of the curve.
#[derive(Debug, Clone, Copy)]
struct PreparedCurve {
    curve: Curve,
    unity: UnityRegion,
}

impl PreparedCurve {
    #[inline]
    fn new(curve: Curve) -> Self {
        let unity = match curve {
            Curve::Compressor {
                threshold,
                ratio,
                knee,
            } => {
                if ratio.max(1.0) == 1.0 {
                    UnityRegion::All
                } else {
                    let identity_edge = threshold - knee.max(0.0) * 0.5;
                    let safe_edge = identity_edge - FAST_PATH_GUARD_DB;

                    if safe_edge <= dsp::SILENCE_DB {
                        UnityRegion::None
                    } else {
                        UnityRegion::Below(dsp::from_db(safe_edge))
                    }
                }
            }
            Curve::Expander {
                threshold,
                ratio,
                knee,
                range,
            } => {
                if ratio.max(1.0) == 1.0 || range.max(0.0) == 0.0 {
                    UnityRegion::All
                } else {
                    let identity_edge = threshold + knee.max(0.0) * 0.5;
                    let safe_edge = identity_edge + FAST_PATH_GUARD_DB;

                    UnityRegion::Above(dsp::from_db(safe_edge))
                }
            }
        };

        Self { curve, unity }
    }

    #[inline]
    fn gain(self, level: f32, input_db: Option<f32>, peak: &mut Peak) -> f32 {
        if self.unity.contains(level) {
            peak.observe_unity(level);
            return 1.0;
        }

        let input_db = input_db.unwrap_or_else(|| dsp::to_db(level));
        let output_db = self.curve.out_db(input_db);

        peak.observe(level, input_db, output_db);

        // This catches the exact boundary and the deliberately conservative
        // guard strip without paying for a power when the full curve confirms
        // that its result is unchanged.
        if output_db == input_db {
            1.0
        } else {
            dsp::from_db(output_db - input_db)
        }
    }
}

/// A threshold prepared for hold comparisons. Most samples can be classified
/// in the linear domain; the narrow ambiguous strip retains the exact original
/// dB comparison.
#[derive(Debug, Clone, Copy)]
struct Threshold {
    db: f32,
    below: f32,
    above: f32,
    always_at_or_above: bool,
}

impl Threshold {
    #[inline]
    fn new(db: f32) -> Self {
        if db <= dsp::SILENCE_DB {
            return Self {
                db,
                below: 0.0,
                above: 0.0,
                always_at_or_above: true,
            };
        }

        Self {
            db,
            below: dsp::from_db(db - FAST_PATH_GUARD_DB),
            above: dsp::from_db(db + FAST_PATH_GUARD_DB),
            always_at_or_above: false,
        }
    }

    #[inline]
    fn is_at_or_above(self, level: f32, input_db: &mut Option<f32>) -> bool {
        if self.always_at_or_above {
            return true;
        }

        if level < self.below {
            return false;
        }

        if level > self.above {
            return true;
        }

        let db = dsp::to_db(level);
        *input_db = Some(db);
        db >= self.db
    }
}

/// What the curve did at the loudest detector level seen so far.
#[derive(Debug, Clone, Copy)]
enum PeakOutput {
    Silence,
    Unity,
    Curve { input_db: f32, output_db: f32 },
}

/// The loudest detector level in a block and the curve output at that moment.
/// Tracking it in the linear domain lets any number of unity samples share the
/// one logarithm needed to report the final peak to the UI.
#[derive(Debug, Clone, Copy)]
struct Peak {
    level: f32,
    output: PeakOutput,
}

impl Peak {
    #[inline]
    fn new() -> Self {
        Self {
            level: 0.0,
            output: PeakOutput::Silence,
        }
    }

    #[inline]
    fn observe_unity(&mut self, level: f32) {
        if level <= self.level {
            return;
        }

        self.level = level;
        self.output = PeakOutput::Unity;
    }

    #[inline]
    fn observe(&mut self, level: f32, input_db: f32, output_db: f32) {
        if level <= self.level {
            return;
        }

        self.level = level;
        self.output = PeakOutput::Curve {
            input_db,
            output_db,
        };
    }

    #[inline]
    fn finish(self) -> (f32, f32) {
        match self.output {
            PeakOutput::Silence => (dsp::SILENCE_DB, dsp::SILENCE_DB),
            PeakOutput::Unity => {
                let input_db = dsp::to_db(self.level);
                (input_db, input_db)
            }
            PeakOutput::Curve {
                input_db,
                output_db,
            } => (input_db, output_db),
        }
    }
}

/// One sample of a control signal, falling back to its first channel when it is
/// narrower than what it is detecting for.
#[inline]
fn sample_of(signal: &Signal<'_>, channel: usize, index: usize) -> f32 {
    let channel = channel.min(signal.channels().saturating_sub(1));

    signal
        .get(channel)
        .and_then(|block| block.get(index))
        .copied()
        .unwrap_or(0.0)
}

/// Turn a time in milliseconds into the one-pole coefficient for it.
#[inline]
pub(super) fn time_coeff(ms: f32, ctx: &Ctx) -> f32 {
    dsp::dynamics::time_coeff(ms, ctx.rate)
}

/// Turn a time in milliseconds into a number of samples.
#[inline]
pub(super) fn time_samples(ms: f32, ctx: &Ctx) -> u32 {
    if ms <= 0.0 {
        return 0;
    }

    (ms * 0.001 * ctx.rate).max(0.0) as u32
}

#[cfg(test)]
mod tests {
    use api::MAX_CHANNELS;
    use dsp::{Detector, EnvelopeFollower};

    use super::{Config, Curve, Shaper, Signal};
    use crate::MAX_BLOCK_FRAMES;
    use crate::plugins::{Aux, Blocks, Ctx, Levels};

    const RATE: f32 = 48_000.0;

    fn process(shaper: &mut Shaper, config: &Config, audio: &mut [Vec<f32>]) -> (f32, f32) {
        let frames = audio.first().map_or(0, Vec::len);
        assert!(audio.iter().all(|block| block.len() == frames));

        let mut blocks = Blocks::new(audio.iter_mut().map(Vec::as_mut_slice));
        let mut levels = Levels::default();

        shaper.process(
            config,
            &mut blocks,
            &Aux::default(),
            &Ctx { rate: RATE, frames },
            &mut levels,
        );

        levels
            .operating()
            .expect("a non-empty block reports an operating point")
    }

    /// A peak and an RMS reading, or nothing where the block was empty.
    type Reading = Option<(f32, f32)>;

    /// Run one block with an external key, returning what the audio meters and
    /// the operating point each read.
    fn process_keyed(
        shaper: &mut Shaper,
        config: &Config,
        audio: &mut [Vec<f32>],
        key: &[f32],
    ) -> (Reading, Reading) {
        let frames = audio.first().map_or(0, Vec::len);

        let mut blocks = Blocks::new(audio.iter_mut().map(Vec::as_mut_slice));
        let mut levels = Levels::default();
        let aux = Aux::keyed(Signal::new(std::iter::once(key)));

        shaper.process(
            config,
            &mut blocks,
            &aux,
            &Ctx { rate: RATE, frames },
            &mut levels,
        );

        (levels.audio(), levels.operating())
    }

    /// The `in` and `out` meters follow the audio; the operating point follows
    /// the key. They coincide until something is keyed from elsewhere, which is
    /// why one pair of numbers did for as long as nothing could be.
    #[test]
    fn a_keyed_detector_meters_the_audio_and_plots_the_key() {
        let config = Config {
            curve: Curve::Compressor {
                threshold: -40.0,
                ratio: 20.0,
                knee: 0.0,
            },
            attack: 0.0,
            release: 0.0,
            hold: 0,
            makeup: 1.0,
            detector: Detector::Peak,
            linked: true,
        };

        // Quiet programme, loud key: the two cannot be confused for each other,
        // and the key is what decides how hard the programme is squashed.
        let quiet = dsp::from_db(-20.0);
        let loud = dsp::from_db(-3.0);

        let mut shaper = Shaper::default();
        let mut audio = vec![vec![quiet; 64]];
        let key = vec![loud; 64];

        let (audio_levels, operating) = process_keyed(&mut shaper, &config, &mut audio, &key);

        let (in_db, out_db) = audio_levels.expect("a non-empty block meters its audio");
        let (detector_db, _) = operating.expect("a keyed detector has an operating point");

        // The meter reads the programme, not the key.
        assert_close(in_db, -20.0);

        // The curve is plotted where the detector actually got to.
        assert_close(detector_db, -3.0);

        // And the reduction really was driven by the key: a -20 dB programme
        // would not have tripped a -40 dB threshold by anything like this much.
        assert!(
            out_db < in_db - 20.0,
            "the key did not drive the gain: {in_db} in, {out_db} out"
        );
    }

    fn assert_close(actual: f32, expected: f32) {
        let tolerance = 2.0e-6 * expected.abs().max(1.0);
        assert!(
            (actual - expected).abs() <= tolerance,
            "{actual} differs from {expected}"
        );
    }

    #[test]
    fn gain_storage_is_reserved_and_reused_across_varying_block_lengths() {
        let mut shaper = Shaper::default();
        let capacities = shaper.gain.each_ref().map(Vec::capacity);
        let pointers = shaper.gain.each_ref().map(|gain| gain.as_ptr());

        assert!(
            capacities
                .iter()
                .all(|capacity| *capacity >= MAX_BLOCK_FRAMES)
        );

        let config = Config {
            curve: Curve::Compressor {
                threshold: -18.0,
                ratio: 1.0,
                knee: 6.0,
            },
            linked: false,
            ..Config::default()
        };

        for frames in [32, 511, MAX_BLOCK_FRAMES, 7, 2048] {
            let mut audio = vec![vec![0.25; frames], vec![-0.5; frames]];
            process(&mut shaper, &config, &mut audio);

            for channel in 0..MAX_CHANNELS {
                assert_eq!(shaper.gain[channel].capacity(), capacities[channel]);
                assert_eq!(shaper.gain[channel].as_ptr(), pointers[channel]);
                assert_eq!(shaper.gain[channel].len(), frames);
            }
        }
    }

    #[test]
    fn compressor_process_links_peak_gain_and_applies_makeup() {
        let makeup = dsp::from_db(6.0);
        let base = vec![vec![1.0, 0.25], vec![0.1, 0.8]];
        let mut linked_audio = base.clone();
        let mut unlinked_audio = base.clone();

        let linked = Config {
            curve: Curve::Compressor {
                threshold: -12.0,
                ratio: 2.0,
                knee: 0.0,
            },
            attack: 0.0,
            release: 0.0,
            hold: 0,
            makeup,
            detector: Detector::Peak,
            linked: true,
        };
        let unlinked = Config {
            linked: false,
            ..linked
        };

        let linked_levels = process(&mut Shaper::default(), &linked, &mut linked_audio);
        process(&mut Shaper::default(), &unlinked, &mut unlinked_audio);

        for index in 0..base[0].len() {
            let detector = base[0][index].abs().max(base[1][index].abs());
            let input_db = dsp::to_db(detector);
            let output_db = dsp::compressor_out_db(input_db, -12.0, 2.0, 0.0);
            let gain = dsp::from_db(output_db - input_db);

            assert_close(linked_audio[0][index], base[0][index] * gain * makeup);
            assert_close(linked_audio[1][index], base[1][index] * gain * makeup);
        }

        // The quiet right side is below threshold when unlinked, but follows
        // the loud left side's reduction when linked.
        assert_close(unlinked_audio[1][0], base[1][0] * makeup);
        assert!(linked_audio[1][0] < unlinked_audio[1][0]);
        assert_close(linked_levels.0, 0.0);
        assert_close(linked_levels.1, -6.0);
    }

    #[test]
    fn rms_detection_is_preserved_through_the_process_path() {
        let base = vec![vec![1.0, 0.0, 0.0, 0.25]];
        let mut peak_audio = base.clone();
        let mut rms_audio = base;
        let peak = Config {
            curve: Curve::Compressor {
                threshold: -6.0,
                ratio: 4.0,
                knee: 0.0,
            },
            attack: 0.5,
            release: 0.5,
            hold: 0,
            makeup: 1.0,
            detector: Detector::Peak,
            linked: false,
        };
        let rms = Config {
            detector: Detector::Rms,
            ..peak
        };

        process(&mut Shaper::default(), &peak, &mut peak_audio);
        process(&mut Shaper::default(), &rms, &mut rms_audio);

        // On the first sample the peak follower reaches 0.5, while the RMS
        // follower reaches sqrt(0.5). Only the latter is clearly over -6 dB.
        assert!(rms_audio[0][0] < peak_audio[0][0]);
        assert_close(peak_audio[0][0], 1.0);
    }

    #[test]
    fn expander_process_holds_open_for_exactly_the_configured_samples() {
        let config = Config {
            curve: Curve::Expander {
                threshold: -6.0,
                ratio: 2.0,
                knee: 0.0,
                range: 60.0,
            },
            attack: 0.0,
            release: 0.0,
            hold: 2,
            makeup: 1.0,
            detector: Detector::Peak,
            linked: false,
        };
        let mut audio = vec![vec![1.0, 0.1, 0.1, 0.1]];

        process(&mut Shaper::default(), &config, &mut audio);

        assert_close(audio[0][0], 1.0);
        assert_close(audio[0][1], 0.1);
        assert_close(audio[0][2], 0.1);

        let input_db = dsp::to_db(0.1);
        let output_db = dsp::expander_out_db(input_db, -6.0, 2.0, 0.0, 60.0);
        assert_close(audio[0][3], 0.1 * dsp::from_db(output_db - input_db));
        assert!(audio[0][3] < audio[0][2]);
    }

    #[test]
    fn reset_clears_both_the_expander_envelope_and_hold() {
        let config = Config {
            curve: Curve::Expander {
                threshold: -6.0,
                ratio: 4.0,
                knee: 0.0,
                range: 60.0,
            },
            attack: 0.0,
            release: 0.9,
            hold: 8,
            makeup: 1.0,
            detector: Detector::Peak,
            linked: false,
        };
        let mut reset = Shaper::default();
        let mut continuous = Shaper::default();

        for shaper in [&mut reset, &mut continuous] {
            let mut loud = vec![vec![1.0]];
            process(shaper, &config, &mut loud);
        }

        reset.reset();

        let mut after_reset = vec![vec![0.1]];
        let mut without_reset = after_reset.clone();
        process(&mut reset, &config, &mut after_reset);
        process(&mut continuous, &config, &mut without_reset);

        assert!(after_reset[0][0] < without_reset[0][0]);
        assert_close(without_reset[0][0], 0.1);
    }

    /// A literal copy of the pre-optimization scalar algorithm. Keeping this in
    /// the tests makes link, detector, hold, reporting, and state transitions a
    /// bit-exact oracle for all future hot-path changes.
    #[derive(Default)]
    struct ReferenceShaper {
        followers: [EnvelopeFollower; MAX_CHANNELS],
        hold: [u32; MAX_CHANNELS],
    }

    impl ReferenceShaper {
        fn reset(&mut self) {
            for follower in &mut self.followers {
                follower.reset();
            }

            self.hold = [0; MAX_CHANNELS];
        }

        fn process(&mut self, config: &Config, audio: &mut [Vec<f32>]) -> (f32, f32) {
            let channels = audio.len().min(MAX_CHANNELS);
            let frames = audio.first().map_or(0, Vec::len);
            let detector_channels = if config.linked { 1 } else { channels };
            let mut gain: [Vec<f32>; MAX_CHANNELS] = std::array::from_fn(|_| vec![1.0; frames]);
            let threshold = config.curve.threshold();
            let mut peak_input_db = dsp::SILENCE_DB;
            let mut peak_output_db = dsp::SILENCE_DB;

            for channel in 0..detector_channels {
                let follower = &mut self.followers[channel];
                let hold = &mut self.hold[channel];

                for (index, gain) in gain[channel].iter_mut().enumerate() {
                    let sample = if config.linked {
                        let mut peak = 0.0f32;

                        for candidate in 0..MAX_CHANNELS {
                            let sample = audio
                                .get(candidate)
                                .and_then(|block| block.get(index))
                                .copied()
                                .unwrap_or(0.0);
                            peak = peak.max(sample.abs());
                        }

                        peak
                    } else {
                        audio[channel][index]
                    };

                    let level =
                        follower.process(sample, config.detector, config.attack, config.release);
                    let input_db = dsp::to_db(level);
                    let mut output_db = config.curve.out_db(input_db);

                    if config.hold > 0 {
                        if input_db >= threshold {
                            *hold = config.hold;
                        } else if *hold > 0 {
                            *hold -= 1;
                            output_db = input_db;
                        }
                    }

                    *gain = dsp::from_db(output_db - input_db);

                    if input_db > peak_input_db {
                        peak_input_db = input_db;
                        peak_output_db = output_db;
                    }
                }
            }

            for (channel, audio) in audio.iter_mut().enumerate().take(channels) {
                let source = if config.linked { 0 } else { channel };

                for (sample, gain) in audio.iter_mut().zip(gain[source].iter()) {
                    *sample *= *gain * config.makeup;
                }
            }

            (peak_input_db, peak_output_db)
        }
    }

    fn assert_bit_exact(
        actual_audio: &[Vec<f32>],
        expected_audio: &[Vec<f32>],
        actual_levels: (f32, f32),
        expected_levels: (f32, f32),
        context: &str,
    ) {
        for (channel, (actual, expected)) in actual_audio.iter().zip(expected_audio).enumerate() {
            for (index, (&actual, &expected)) in actual.iter().zip(expected).enumerate() {
                assert_eq!(
                    actual.to_bits(),
                    expected.to_bits(),
                    "{context}: channel {channel}, sample {index}: {actual} != {expected}"
                );
            }
        }

        assert_eq!(
            actual_levels.0.to_bits(),
            expected_levels.0.to_bits(),
            "{context}: reported input"
        );
        assert_eq!(
            actual_levels.1.to_bits(),
            expected_levels.1.to_bits(),
            "{context}: reported output"
        );
    }

    fn source_block(config: &Config, frames: usize, block: usize) -> Vec<Vec<f32>> {
        let threshold = config.curve.threshold();
        let identity_edge = match config.curve {
            Curve::Compressor { knee, .. } => threshold - knee.max(0.0) * 0.5,
            Curve::Expander { knee, .. } => threshold + knee.max(0.0) * 0.5,
        };
        let threshold_amplitude = dsp::from_db(threshold);
        let edge_amplitude = dsp::from_db(identity_edge);
        let around_threshold = [
            f32::from_bits(threshold_amplitude.to_bits().saturating_sub(1)),
            threshold_amplitude,
            f32::from_bits(threshold_amplitude.to_bits().saturating_add(1)),
        ];
        let around_edge = [
            f32::from_bits(edge_amplitude.to_bits().saturating_sub(1)),
            edge_amplitude,
            f32::from_bits(edge_amplitude.to_bits().saturating_add(1)),
        ];
        let values = [
            0.0,
            dsp::from_db(-100.0),
            0.015,
            around_threshold[0],
            around_threshold[1],
            around_threshold[2],
            around_edge[0],
            around_edge[1],
            around_edge[2],
            0.08,
            0.25,
            0.7,
            1.0,
        ];

        let left = (0..frames)
            .map(|index| {
                let value = values[(index + block * 3) % values.len()];
                if (index + block).is_multiple_of(3) {
                    -value
                } else {
                    value
                }
            })
            .collect();
        let right = (0..frames)
            .map(|index| {
                let value = values[(index * 5 + block + 4) % values.len()];
                if (index + block).is_multiple_of(2) {
                    value * 0.73
                } else {
                    -value * 0.73
                }
            })
            .collect();

        vec![left, right]
    }

    #[test]
    fn optimized_process_is_bit_exact_to_the_scalar_path_across_all_modes() {
        let curves = [
            Curve::Compressor {
                threshold: -18.0,
                ratio: 3.5,
                knee: 8.0,
            },
            Curve::Expander {
                threshold: -36.0,
                ratio: 3.0,
                knee: 10.0,
                range: 42.0,
            },
        ];

        for curve in curves {
            for detector in [Detector::Peak, Detector::Rms] {
                for linked in [false, true] {
                    let is_expander = matches!(curve, Curve::Expander { .. });
                    let config = Config {
                        curve,
                        attack: 0.37,
                        release: 0.91,
                        hold: if is_expander { 5 } else { 0 },
                        makeup: if is_expander { 0.8 } else { 1.2 },
                        detector,
                        linked,
                    };
                    let mut optimized = Shaper::default();
                    let mut reference = ReferenceShaper::default();

                    for (block, frames) in [1, 17, 64, 3, 257, 8].into_iter().enumerate() {
                        if block == 3 {
                            optimized.reset();
                            reference.reset();
                        }

                        let source = source_block(&config, frames, block);
                        let mut actual = source.clone();
                        let mut expected = source;
                        let actual_levels = process(&mut optimized, &config, &mut actual);
                        let expected_levels = reference.process(&config, &mut expected);
                        let context =
                            format!("{curve:?}, {detector:?}, linked={linked}, block={block}");

                        assert_bit_exact(
                            &actual,
                            &expected,
                            actual_levels,
                            expected_levels,
                            &context,
                        );
                    }
                }
            }
        }
    }
}
