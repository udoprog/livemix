//! The machinery a compressor and an expander share.

use api::MAX_CHANNELS;
use dsp::descriptor::expander;
use dsp::{Detector, EnvelopeFollower, KeyBand, KeyState};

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

    /// The same curve with its threshold moved, which is all hysteresis does:
    /// the shape is untouched and slides, so the knee stays the width the
    /// control says it is at both of the thresholds the detector switches on.
    #[inline]
    fn with_threshold(self, threshold: f32) -> Self {
        match self {
            Curve::Compressor { ratio, knee, .. } => Curve::Compressor {
                threshold,
                ratio,
                knee,
            },
            Curve::Expander {
                ratio, knee, range, ..
            } => Curve::Expander {
                threshold,
                ratio,
                knee,
                range,
            },
        }
    }
}

/// Everything decoded from a dynamics plugin's parameters.
#[derive(Debug, Clone, Copy)]
pub(super) struct Config {
    pub(super) curve: Curve,
    pub(super) attack: f32,
    pub(super) release: f32,
    pub(super) hold: u32,
    /// How far under the threshold the level must fall before the detector lets
    /// go. Zero is one threshold both ways, and the plugins that have no such
    /// control leave it there.
    pub(super) hysteresis: f32,
    pub(super) makeup: f32,
    pub(super) detector: Detector,
    pub(super) linked: bool,
    /// The band the detector listens through, which is not the band that comes
    /// out.
    pub(super) key: KeyBand,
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
            hysteresis: 0.0,
            makeup: 1.0,
            detector: Detector::Peak,
            linked: true,
            key: KeyBand::default(),
        }
    }
}

/// The running state of a dynamics processor.
pub(super) struct Shaper {
    followers: [EnvelopeFollower; MAX_CHANNELS],
    hold: [u32; MAX_CHANNELS],
    /// Which side of its two thresholds each detector last came down on. This
    /// is what hysteresis is: the answer depends on the previous answer.
    open: [bool; MAX_CHANNELS],
    key: [KeyState; MAX_CHANNELS],
    gain: [Vec<f32>; MAX_CHANNELS],
}

impl Default for Shaper {
    fn default() -> Self {
        Self {
            followers: [EnvelopeFollower::default(); MAX_CHANNELS],
            hold: [0; MAX_CHANNELS],
            open: [false; MAX_CHANNELS],
            key: [KeyState::default(); MAX_CHANNELS],
            // A graph quantum cannot exceed this size. Reserving here keeps a
            // first block, and every later block-size change within the graph's
            // contract, from asking the allocator for memory on the audio
            // thread.
            gain: std::array::from_fn(|_| Vec::with_capacity(crate::MAX_BLOCK_FRAMES)),
        }
    }
}

impl Shaper {
    /// Forget the levels, the key filters, and any hold in progress.
    pub(super) fn reset(&mut self) {
        for follower in &mut self.followers {
            follower.reset();
        }

        for key in &mut self.key {
            key.reset();
        }

        self.hold = [0; MAX_CHANNELS];
        // Shut rather than open: a detector that resumed open would pass the
        // first block of whatever it was reset for.
        self.open = [false; MAX_CHANNELS];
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

        // Split up front so the detector closures can hold the key filters
        // while `compute` holds everything else. They are disjoint fields, but
        // only a destructure says so.
        let Shaper {
            followers,
            hold,
            open,
            key,
            gain: gains,
        } = self;

        // Decided once per block and copied into the closures, which is what
        // lets one band drive every channel's own delay memory.
        let band = config.key;

        // Linked detection produces one gain for everything, so only the first
        // slot is filled and every channel reads it.
        let detector_channels = if config.linked { 1 } else { channels };

        for gain in gains.iter_mut().take(detector_channels) {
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
        //
        // The key filter runs inside each closure, per channel and *before* the
        // linked fold. That order is the whole point: the fold rectifies, so a
        // filter after it would be a filter on the envelope rather than on the
        // signal that made it. `KeyBand::process` is two branches on values
        // that are constant for the block — negligible beside the curve's own
        // logarithm, and far cheaper than eight copies of these four arms.
        let (peak_input_db, peak_output_db) = match (aux.get(dsp::INPUT_SIDECHAIN), config.linked) {
            (Control::External(signal), true) => Self::compute(
                followers,
                hold,
                open,
                gains,
                config,
                detector_channels,
                |_channel, index| {
                    let mut peak = 0.0f32;

                    for channel in 0..MAX_CHANNELS {
                        let sample =
                            band.process(&mut key[channel], sample_of(&signal, channel, index));

                        peak = peak.max(sample.abs());
                    }

                    peak
                },
            ),
            (Control::External(signal), false) => Self::compute(
                followers,
                hold,
                open,
                gains,
                config,
                detector_channels,
                |channel, index| {
                    band.process(&mut key[channel], sample_of(&signal, channel, index))
                },
            ),
            (Control::Internal, true) => Self::compute(
                followers,
                hold,
                open,
                gains,
                config,
                detector_channels,
                |_channel, index| {
                    let mut peak = 0.0f32;

                    for channel in 0..MAX_CHANNELS {
                        let sample = audio
                            .get(channel)
                            .and_then(|block| block.get(index))
                            .copied()
                            .unwrap_or(0.0);

                        peak = peak.max(band.process(&mut key[channel], sample).abs());
                    }

                    peak
                },
            ),
            (Control::Internal, false) => Self::compute(
                followers,
                hold,
                open,
                gains,
                config,
                detector_channels,
                |channel, index| {
                    let sample = audio
                        .get(channel)
                        .and_then(|block| block.get(index))
                        .copied()
                        .unwrap_or(0.0);

                    band.process(&mut key[channel], sample)
                },
            ),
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

                let Some(gain) = gains.get(source) else {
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

                let Some(gain) = gains.get(source) else {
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
    /// Takes the state it touches field by field rather than `&mut self`, so
    /// that the caller's detector closure can keep the key filters.
    fn compute(
        followers: &mut [EnvelopeFollower; MAX_CHANNELS],
        holds: &mut [u32; MAX_CHANNELS],
        opens: &mut [bool; MAX_CHANNELS],
        gains: &mut [Vec<f32>; MAX_CHANNELS],
        config: &Config,
        detector_channels: usize,
        mut detect: impl FnMut(usize, usize) -> f32,
    ) -> (f32, f32) {
        let mut peak = Peak::new();

        // Nothing to remember between samples: no hold to run down, and one
        // threshold rather than two. What a level means does not depend on what
        // the last one meant, so the curve is the whole story.
        if config.hold == 0 && config.hysteresis <= 0.0 {
            let curve = PreparedCurve::new(config.curve);

            for channel in 0..detector_channels {
                let Some(gain) = gains.get_mut(channel) else {
                    continue;
                };

                let follower = &mut followers[channel];

                for (index, gain) in gain.iter_mut().enumerate() {
                    let sample = detect(channel, index);
                    let level =
                        follower.process(sample, config.detector, config.attack, config.release);

                    *gain = curve.gain(level, None, &mut peak);
                }
            }

            return peak.finish();
        }

        // One curve and one threshold for each state the detector can be in.
        // At zero hysteresis the two are the same pair, which is the plain held
        // curve with a hold counter on it.
        let closed_db = config.curve.threshold();
        let open_db = expander::threshold_of(closed_db, config.hysteresis, true);

        let closed_curve = PreparedCurve::new(config.curve);
        let open_curve = PreparedCurve::new(config.curve.with_threshold(open_db));

        let closed_gate = Threshold::new(closed_db);
        let open_gate = Threshold::new(open_db);

        for channel in 0..detector_channels {
            let Some(gain) = gains.get_mut(channel) else {
                continue;
            };

            let follower = &mut followers[channel];
            let hold = &mut holds[channel];
            let open = &mut opens[channel];

            for (index, gain) in gain.iter_mut().enumerate() {
                let sample = detect(channel, index);
                let level =
                    follower.process(sample, config.detector, config.attack, config.release);
                let mut input_db = None;

                // **What it takes to stay open is not what it took to open.**
                // Already through the door, the level is measured against the
                // lower of the two thresholds, so it has the hysteresis to
                // spend before the door shuts behind it. That is the thing a
                // hold cannot do: a hold is a time, and a signal parked on the
                // threshold outlasts every time there is.
                *open = if *open {
                    open_gate.is_at_or_above(level, &mut input_db)
                } else {
                    closed_gate.is_at_or_above(level, &mut input_db)
                };

                let held_open = if *open {
                    *hold = config.hold;
                    false
                } else if *hold > 0 {
                    *hold -= 1;
                    // Held open: the curve is ignored for as long as the hold
                    // lasts, so a gate does not chatter on a signal hovering at
                    // its threshold.
                    true
                } else {
                    false
                };

                // The curve follows the threshold the detector just judged
                // itself against. Reading them off the same state is what keeps
                // the gain continuous across the moment it switches.
                *gain = if held_open {
                    peak.observe_unity(level);
                    1.0
                } else if *open {
                    open_curve.gain(level, input_db, &mut peak)
                } else {
                    closed_curve.gain(level, input_db, &mut peak)
                };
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
    use dsp::descriptor::expander;
    use dsp::{Detector, EnvelopeFollower, KeyBand};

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
            ..Config::default()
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
            ..Config::default()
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
            ..Config::default()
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
            ..Config::default()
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
            ..Config::default()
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

    /// **The thing a hold cannot do.** A level parked just under the threshold
    /// outlasts every hold there is, so without hysteresis the gate is shut on
    /// it; with hysteresis the detector that already opened keeps it open,
    /// because what it takes to stay open is lower than what it took to open.
    #[test]
    fn hysteresis_keeps_a_detector_open_on_a_level_that_falls_just_under() {
        let curve = Curve::Expander {
            threshold: -20.0,
            ratio: dsp::INFINITE_RATIO,
            knee: 0.0,
            range: 40.0,
        };

        // No hold at all, so nothing but hysteresis can hold this open.
        let config = |hysteresis| Config {
            curve,
            attack: 0.0,
            release: 0.0,
            hold: 0,
            hysteresis,
            ..Config::default()
        };

        // Loud enough to open, then a hair under the threshold: the level a
        // gate chatters on.
        let over = dsp::from_db(-18.0);
        let under = dsp::from_db(-22.0);
        let block = || vec![vec![over, over, under, under]];

        let mut plain = Shaper::default();
        let mut hysteretic = Shaper::default();

        let mut without = block();
        let mut with = block();

        process(&mut plain, &config(0.0), &mut without);
        process(&mut hysteretic, &config(6.0), &mut with);

        // Both pass the loud samples untouched.
        assert_close(without[0][0], over);
        assert_close(with[0][0], over);

        // Under the threshold the plain gate shuts and the hysteretic one, still
        // inside its 6 dB of room, does not.
        assert!(without[0][2].abs() < under * 0.02, "{}", without[0][2]);
        assert_close(with[0][2], under);
    }

    /// And it is a *latch*, not a wider threshold: a signal that never opened
    /// the detector does not get in on the lower one.
    #[test]
    fn hysteresis_does_not_open_a_detector_that_was_never_open() {
        let config = Config {
            curve: Curve::Expander {
                threshold: -20.0,
                ratio: dsp::INFINITE_RATIO,
                knee: 0.0,
                range: 40.0,
            },
            attack: 0.0,
            release: 0.0,
            hold: 0,
            hysteresis: 6.0,
            ..Config::default()
        };

        // Between the two thresholds the whole way, and never above the upper
        // one: -22 dB is inside the 6 dB of room but never earned it.
        let under = dsp::from_db(-22.0);
        let mut audio = vec![vec![under; 8]];

        process(&mut Shaper::default(), &config, &mut audio);

        for (index, sample) in audio[0].iter().enumerate() {
            assert!(
                sample.abs() < under * 0.02,
                "sample {index} got in: {sample}"
            );
        }
    }

    /// A key filter changes what the detector hears and nothing about what comes
    /// out: the audio is still the audio, and only the decision moves.
    #[test]
    fn a_key_low_cut_stops_a_low_tone_from_opening_a_gate() {
        use core::f32::consts::TAU;

        let curve = Curve::Expander {
            threshold: -20.0,
            ratio: dsp::INFINITE_RATIO,
            knee: 0.0,
            range: 40.0,
        };

        // A loud low tone, which is exactly the thing a key low cut is for.
        let frames = 2_048;
        let tone: Vec<f32> = (0..frames)
            .map(|index| (TAU * 60.0 * index as f32 / RATE).sin())
            .collect();

        let config = |key| Config {
            curve,
            attack: dsp::dynamics::time_coeff(1.0, RATE),
            release: dsp::dynamics::time_coeff(50.0, RATE),
            hold: 0,
            key,
            ..Config::default()
        };

        let mut open = vec![tone.clone()];
        let mut filtered = vec![tone.clone()];

        process(
            &mut Shaper::default(),
            &config(KeyBand::default()),
            &mut open,
        );
        process(
            &mut Shaper::default(),
            &config(KeyBand::new(RATE, 1_000.0, 20_000.0)),
            &mut filtered,
        );

        let peak = |block: &[f32]| {
            block[frames / 2..]
                .iter()
                .fold(0.0f32, |a, b| a.max(b.abs()))
        };

        // Unfiltered, the tone is over the threshold and opens the gate.
        assert!(peak(&open[0]) > 0.5, "{}", peak(&open[0]));
        // Behind a 1 kHz low cut the detector never hears it, so the gate stays
        // shut on the very signal that is passing through it.
        assert!(peak(&filtered[0]) < 0.05, "{}", peak(&filtered[0]));
    }

    /// A literal copy of the pre-optimization scalar algorithm. Keeping this in
    /// the tests makes link, detector, hold, reporting, and state transitions a
    /// bit-exact oracle for all future hot-path changes.
    #[derive(Default)]
    struct ReferenceShaper {
        followers: [EnvelopeFollower; MAX_CHANNELS],
        hold: [u32; MAX_CHANNELS],
        open: [bool; MAX_CHANNELS],
    }

    impl ReferenceShaper {
        fn reset(&mut self) {
            for follower in &mut self.followers {
                follower.reset();
            }

            self.hold = [0; MAX_CHANNELS];
            self.open = [false; MAX_CHANNELS];
        }

        fn process(&mut self, config: &Config, audio: &mut [Vec<f32>]) -> (f32, f32) {
            let channels = audio.len().min(MAX_CHANNELS);
            let frames = audio.first().map_or(0, Vec::len);
            let detector_channels = if config.linked { 1 } else { channels };
            let mut gain: [Vec<f32>; MAX_CHANNELS] = std::array::from_fn(|_| vec![1.0; frames]);
            let threshold = config.curve.threshold();
            let mut peak_input_db = dsp::SILENCE_DB;
            let mut peak_output_db = dsp::SILENCE_DB;

            let open_db = expander::threshold_of(threshold, config.hysteresis, true);

            for channel in 0..detector_channels {
                let follower = &mut self.followers[channel];
                let hold = &mut self.hold[channel];
                let open = &mut self.open[channel];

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

                    // The same Schmitt trigger said the long way: whichever
                    // threshold this detector's state names decides both
                    // whether it stays open and which curve it is on.
                    *open = if *open {
                        input_db >= open_db
                    } else {
                        input_db >= threshold
                    };

                    let curve = if *open {
                        config.curve.with_threshold(open_db)
                    } else {
                        config.curve
                    };

                    let mut output_db = curve.out_db(input_db);

                    if config.hold > 0 {
                        if *open {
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
                    for hysteresis in [0.0, 7.0] {
                        let is_expander = matches!(curve, Curve::Expander { .. });
                        let config = Config {
                            curve,
                            attack: 0.37,
                            release: 0.91,
                            hold: if is_expander { 5 } else { 0 },
                            makeup: if is_expander { 0.8 } else { 1.2 },
                            detector,
                            linked,
                            hysteresis,
                            key: KeyBand::default(),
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
                            let context = format!(
                                "{curve:?}, {detector:?}, linked={linked}, hyst={hysteresis}, block={block}"
                            );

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
}
