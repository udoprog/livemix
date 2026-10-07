//! The machinery a compressor and an expander share.

use api::MAX_CHANNELS;
use dsp::descriptor::expander;
use dsp::{Detector, EnvelopeFollower, KeyBand, KeyState};

use super::{Aux, Blocks, Control, Ctx, Levels};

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

    /// Whether this curve is a step rather than a slope, which is what an
    /// infinite ratio makes an expander: unity on one side of the knee and the
    /// whole range on the other, with nothing in between for a smoothed level to
    /// land on.
    #[inline]
    fn steps(self) -> bool {
        match self {
            Curve::Compressor { .. } => false,
            Curve::Expander { ratio, range, .. } => {
                ratio >= dsp::INFINITE_RATIO && range.max(0.0) > 0.0
            }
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
    pub(super) hysteresis: f32,
    pub(super) makeup: f32,
    pub(super) detector: Detector,
    pub(super) linked: bool,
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
    open: [bool; MAX_CHANNELS],
    key: [KeyState; MAX_CHANNELS],
    gain: [Vec<f32>; MAX_CHANNELS],
    ramped: [f32; MAX_CHANNELS],
}

impl Default for Shaper {
    fn default() -> Self {
        Self {
            followers: [EnvelopeFollower::default(); MAX_CHANNELS],
            hold: [0; MAX_CHANNELS],
            open: [false; MAX_CHANNELS],
            key: [KeyState::default(); MAX_CHANNELS],
            gain: std::array::from_fn(|_| Vec::with_capacity(crate::MAX_BLOCK_FRAMES)),
            ramped: [0.0; MAX_CHANNELS],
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
        self.open = [false; MAX_CHANNELS];
        self.ramped = [0.0; MAX_CHANNELS];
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

        let Shaper {
            followers,
            hold,
            open,
            key,
            gain: gains,
            ramped,
        } = self;

        let detector_channels = if config.linked { 1 } else { channels };

        for gain in gains.iter_mut().take(detector_channels) {
            gain.resize(ctx.frames, 1.0);
        }

        match aux.get(dsp::INPUT_KEY) {
            Control::External(signal) => {
                let last = signal.channels().saturating_sub(1);
                let inputs = sliced(|channel| signal.get(channel.min(last)));
                let width = signal.channels().clamp(1, MAX_CHANNELS);
                Self::listen(
                    config,
                    followers,
                    gains,
                    detector_channels,
                    key,
                    &inputs,
                    width,
                );
            }
            Control::Internal => {
                let inputs = sliced(|channel| audio.get(channel));
                Self::listen(
                    config,
                    followers,
                    gains,
                    detector_channels,
                    key,
                    &inputs,
                    channels,
                );
            }
        }

        let (peak_input_db, peak_output_db) =
            Self::compute(hold, open, gains, ramped, config, detector_channels);

        levels.set_operating(peak_input_db, peak_output_db);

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

    /// Fill the gain arrays with each detector's level: `inputs` through the key
    /// band (for a linked detector the loudest of the first `width`) and the
    /// envelope follower. Both are recurrences, so they share one loop.
    fn listen(
        config: &Config,
        followers: &mut [EnvelopeFollower; MAX_CHANNELS],
        gains: &mut [Vec<f32>; MAX_CHANNELS],
        detector_channels: usize,
        key: &mut [KeyState; MAX_CHANNELS],
        inputs: &[&[f32]; MAX_CHANNELS],
        width: usize,
    ) {
        let band = config.key;
        let sample =
            |channel: usize, index: usize| inputs[channel].get(index).copied().unwrap_or(0.0);

        if config.linked {
            let [gain, ..] = gains;
            let [follower, ..] = followers;

            for (index, slot) in gain.iter_mut().enumerate() {
                let mut peak = 0.0f32;

                for (channel, state) in key.iter_mut().enumerate().take(width) {
                    peak = peak.max(band.process(state, sample(channel, index)).abs());
                }

                *slot = follower.process(peak, config.detector, config.attack, config.release);
            }
        } else {
            for (channel, ((gain, state), follower)) in gains
                .iter_mut()
                .zip(key.iter_mut())
                .zip(followers.iter_mut())
                .enumerate()
                .take(detector_channels)
            {
                for (index, slot) in gain.iter_mut().enumerate() {
                    let sample = band.process(state, sample(channel, index));
                    *slot =
                        follower.process(sample, config.detector, config.attack, config.release);
                }
            }
        }
    }

    /// Turn the detectors' levels, left in the gain arrays by [`Self::listen`],
    /// into gains, returning the operating point at the block's loudest moment.
    fn compute(
        holds: &mut [u32; MAX_CHANNELS],
        opens: &mut [bool; MAX_CHANNELS],
        gains: &mut [Vec<f32>; MAX_CHANNELS],
        rampeds: &mut [f32; MAX_CHANNELS],
        config: &Config,
        detector_channels: usize,
    ) -> (f32, f32) {
        let mut peak = Peak::new();
        let ramp = Ramp::of(config);

        if config.hold == 0 && config.hysteresis <= 0.0 {
            let curve = PreparedCurve::new(config.curve);

            for (gain, ramped) in gains
                .iter_mut()
                .zip(rampeds.iter_mut())
                .take(detector_channels)
            {
                curve.gains(gain, &mut peak);

                if let Some(ramp) = ramp {
                    for slot in gain.iter_mut() {
                        *slot = ramp.step(ramped, *slot);
                    }
                }
            }

            return peak.finish();
        }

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

            let hold = &mut holds[channel];
            let open = &mut opens[channel];
            let ramped = &mut rampeds[channel];

            for gain in gain.iter_mut() {
                let level = *gain;
                let mut input_db = None;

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
                    true
                } else {
                    false
                };

                *gain = if held_open {
                    peak.observe_unity(level);
                    1.0
                } else if *open {
                    open_curve.gain(level, input_db, &mut peak)
                } else {
                    closed_curve.gain(level, input_db, &mut peak)
                };

                if let Some(ramp) = ramp {
                    *gain = ramp.step(ramped, *gain);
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

    /// The region as the levels under the first bound or over the second, so a
    /// run of levels can be tested without matching on it each time.
    #[inline]
    fn bounds(self) -> (f32, f32) {
        match self {
            UnityRegion::None => (f32::NEG_INFINITY, f32::INFINITY),
            UnityRegion::All => (f32::INFINITY, f32::NEG_INFINITY),
            UnityRegion::Below(limit) => (limit, f32::INFINITY),
            UnityRegion::Above(limit) => (f32::NEG_INFINITY, limit),
        }
    }
}

/// How many levels [`PreparedCurve::gains`] converts at a time: enough to keep
/// its loops wide, few enough to live on the stack.
const CHUNK: usize = 64;

/// A curve together with the conservative linear boundary of its identity
/// region. Preparing it once per block replaces the usual log/curve/pow trio
/// with a comparison for samples on the unaffected side of the curve.
#[derive(Debug, Clone, Copy)]
struct PreparedCurve {
    curve: Curve,
    unity: UnityRegion,
    step: Option<f32>,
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
                    let identity_edge = threshold + dsp::expander_knee(ratio, knee) * 0.5;
                    let safe_edge = identity_edge + FAST_PATH_GUARD_DB;

                    UnityRegion::Above(dsp::from_db(safe_edge))
                }
            }
        };

        let step = curve.steps().then(|| curve.threshold());

        Self { curve, unity, step }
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

        if output_db == input_db {
            1.0
        } else {
            dsp::from_db(output_db - input_db)
        }
    }

    /// Turn a block of detector levels into gains in place, as [`Self::gain`]
    /// does one at a time, but on the polynomial conversions (within about
    /// 4e-6 dB of the library ones) and each stage in a loop of its own, so
    /// that no level waits on the one before.
    ///
    /// A step has no slope to absorb the approximation, so a level within the
    /// guard of a step's threshold takes the exact logarithm and lands on the
    /// side it always did.
    fn gains(self, levels: &mut [f32], peak: &mut Peak) {
        let (below, above) = self.unity.bounds();
        let unity = |level: f32| level < below || level > above;

        let mut input = [0.0f32; CHUNK];
        let mut output = [0.0f32; CHUNK];
        let mut gain = [0.0f32; CHUNK];

        for chunk in levels.chunks_mut(CHUNK) {
            if chunk.iter().all(|level| unity(*level)) {
                for slot in chunk {
                    peak.observe_unity(*slot);
                    *slot = 1.0;
                }

                continue;
            }

            let input = &mut input[..chunk.len()];
            let output = &mut output[..chunk.len()];
            let gain = &mut gain[..chunk.len()];

            for (db, level) in input.iter_mut().zip(chunk.iter()) {
                *db = dsp::to_db_approx(*level);
            }

            if let Some(threshold) = self.step {
                for (db, level) in input.iter_mut().zip(chunk.iter()) {
                    if (*db - threshold).abs() < FAST_PATH_GUARD_DB {
                        *db = dsp::to_db(*level);
                    }
                }
            }

            for (out, db) in output.iter_mut().zip(input.iter()) {
                *out = self.curve.out_db(*db);
            }

            for ((gain, out), db) in gain.iter_mut().zip(output.iter()).zip(input.iter()) {
                *gain = dsp::from_db_approx(*out - *db);
            }

            for (((slot, gain), out), db) in chunk
                .iter_mut()
                .zip(gain.iter())
                .zip(output.iter())
                .zip(input.iter())
            {
                let level = *slot;

                *slot = if unity(level) {
                    peak.observe_unity(level);
                    1.0
                } else {
                    peak.observe(level, *db, *out);

                    if *out == *db { 1.0 } else { *gain }
                };
            }
        }
    }
}

/// How near its target a ramp has to get before it is simply put there. A gate
/// whose range says silence has to reach silence, and a one-pole only ever
/// approaches; this is a hundred and forty decibels down, which is under what
/// [`dsp::SILENCE_DB`] calls nothing at all.
const RAMP_SETTLED: f32 = 1.0e-7;

/// The ramp a stepped curve is opened and shut with.
///
/// Every other curve is smoothed by the follower in front of it: the level rises
/// over the attack, and a slope turns that into a gain that rises with it. A
/// step has no slope to do that, so the gain lands on one side or the other
/// within a sample however slowly the level moved, which is a click. Running the
/// same one-pole on the gain itself makes that a fade: the gate opens over the
/// attack and shuts over the release.
#[derive(Debug, Clone, Copy)]
struct Ramp {
    attack: f32,
    release: f32,
}

impl Ramp {
    /// The ramp a configuration wants, which is none at all unless its curve
    /// steps - a slope is already smooth, and a ramp on it would be the attack
    /// counted twice.
    #[inline]
    fn of(config: &Config) -> Option<Self> {
        config.curve.steps().then_some(Self {
            attack: config.attack,
            release: config.release,
        })
    }

    /// Move one sample nearer `target`, keeping where it got to.
    ///
    /// Near a target of magnitude around 1.0 or higher, a float32 ULP is itself
    /// wider than [`RAMP_SETTLED`], so the geometric approach can reach a point
    /// where `coeff * (*held - target)` rounds right back to `*held - target`:
    /// the arithmetic has truly gone as far as it can and would otherwise sit
    /// one ULP short of unity forever. Treat `next == *held` as settled too, so
    /// a fully open gate actually reaches exact unity rather than being pinned
    /// one bit under it.
    #[inline]
    fn step(self, held: &mut f32, target: f32) -> f32 {
        let coeff = if target > *held {
            self.attack
        } else {
            self.release
        };

        let next = target + coeff * (*held - target);

        *held = if next == *held || (next - target).abs() < RAMP_SETTLED {
            target
        } else {
            next
        };

        *held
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

/// Every channel a detector may read, resolved once per block, with a missing
/// one read as silence.
#[inline]
fn sliced<'a>(get: impl Fn(usize) -> Option<&'a [f32]>) -> [&'a [f32]; MAX_CHANNELS] {
    std::array::from_fn(|channel| get(channel).unwrap_or(&[]))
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

    use super::{Config, Curve, FAST_PATH_GUARD_DB, Peak, PreparedCurve, Shaper};
    use crate::MAX_BLOCK_FRAMES;
    use crate::plugins::Signal;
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

        let quiet = dsp::from_db(-20.0);
        let loud = dsp::from_db(-3.0);

        let mut shaper = Shaper::default();
        let mut audio = vec![vec![quiet; 64]];
        let key = vec![loud; 64];

        let (audio_levels, operating) = process_keyed(&mut shaper, &config, &mut audio, &key);

        let (in_db, out_db) = audio_levels.expect("a non-empty block meters its audio");
        let (detector_db, _) = operating.expect("a keyed detector has an operating point");

        assert_close(in_db, -20.0);

        assert_close(detector_db, -3.0);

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

        let config = |hysteresis| Config {
            curve,
            attack: 0.0,
            release: 0.0,
            hold: 0,
            hysteresis,
            ..Config::default()
        };

        let over = dsp::from_db(-18.0);
        let under = dsp::from_db(-22.0);
        let block = || vec![vec![over, over, under, under]];

        let mut plain = Shaper::default();
        let mut hysteretic = Shaper::default();

        let mut without = block();
        let mut with = block();

        process(&mut plain, &config(0.0), &mut without);
        process(&mut hysteretic, &config(6.0), &mut with);

        assert_close(without[0][0], over);
        assert_close(with[0][0], over);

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

    /// **A gate opens as a fade and shuts as one.** An infinite ratio is a step,
    /// and a step is what the follower in front of it cannot smooth: the level
    /// takes the whole attack to cross the threshold and then the gain goes from
    /// nothing to unity between two samples, which is a click. Both edges are
    /// read here as the biggest jump between neighbouring samples, which is the
    /// whole level when the gate steps and a fraction of it when it fades.
    #[test]
    fn a_gate_at_an_infinite_ratio_opens_and_shuts_as_a_fade() {
        let config = Config {
            curve: Curve::Expander {
                threshold: -20.0,
                ratio: dsp::INFINITE_RATIO,
                knee: 0.0,
                range: -dsp::SILENCE_DB,
            },
            attack: dsp::dynamics::time_coeff(5.0, RATE),
            release: dsp::dynamics::time_coeff(20.0, RATE),
            ..Config::default()
        };

        let biggest_jump = |block: &[f32]| {
            block
                .windows(2)
                .map(|pair| (pair[1] - pair[0]).abs())
                .fold(0.0f32, f32::max)
        };

        let frames = MAX_BLOCK_FRAMES;
        let loud = dsp::from_db(-6.0);
        let quiet = dsp::from_db(-30.0);

        let mut shaper = Shaper::default();

        let mut opening = vec![vec![loud; frames]];
        process(&mut shaper, &config, &mut opening);

        assert!(
            opening[0][frames - 1] > loud * 0.999,
            "the gate never opened: {}",
            opening[0][frames - 1]
        );

        assert!(
            biggest_jump(&opening[0]) < loud * 0.01,
            "the gate opened in one step of {}",
            biggest_jump(&opening[0])
        );

        // The level drops under the threshold without going away, so what the
        // gate does on the way down can be read off the audio at all. Three
        // blocks, because a fade to silence is longer than one holds.
        let mut shutting = Vec::new();

        for _ in 0..3 {
            let mut block = vec![vec![quiet; frames]];
            process(&mut shaper, &config, &mut block);
            shutting.extend_from_slice(&block[0]);
        }

        assert!(
            shutting[0] > quiet * 0.99,
            "the gate was already shut on the first sample under the threshold: {}",
            shutting[0]
        );

        // All the way to nothing, rather than to a trickle a one-pole would
        // leave for ever: a range this deep is silence and has to reach it.
        assert_eq!(shutting[shutting.len() - 1], 0.0);

        assert!(
            biggest_jump(&shutting) < quiet * 0.01,
            "the gate shut in one step of {}",
            biggest_jump(&shutting)
        );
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

        assert!(peak(&open[0]) > 0.5, "{}", peak(&open[0]));
        assert!(peak(&filtered[0]) < 0.05, "{}", peak(&filtered[0]));
    }

    /// A literal copy of the pre-optimization scalar algorithm, on the library
    /// conversions. Keeping this in the tests makes link, detector, hold,
    /// reporting, and state transitions an oracle, to within [`MATCH_DB`], for
    /// all future hot-path changes.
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

    /// How far the hot path may stray from the reference: the polynomial
    /// conversions, through the steepest slope the oracle configurations draw,
    /// stay well inside a ten-thousandth of a decibel.
    const MATCH_DB: f32 = 1e-4;

    fn assert_matches(
        actual_audio: &[Vec<f32>],
        expected_audio: &[Vec<f32>],
        actual_levels: (f32, f32),
        expected_levels: (f32, f32),
        context: &str,
    ) {
        let ratio = dsp::from_db(MATCH_DB) - 1.0;

        for (channel, (actual, expected)) in actual_audio.iter().zip(expected_audio).enumerate() {
            for (index, (&actual, &expected)) in actual.iter().zip(expected).enumerate() {
                assert!(
                    (actual - expected).abs() <= expected.abs() * ratio,
                    "{context}: channel {channel}, sample {index}: {actual} != {expected}"
                );
            }
        }

        assert!(
            (actual_levels.0 - expected_levels.0).abs() <= MATCH_DB,
            "{context}: reported input {} != {}",
            actual_levels.0,
            expected_levels.0
        );
        assert!(
            (actual_levels.1 - expected_levels.1).abs() <= MATCH_DB,
            "{context}: reported output {} != {}",
            actual_levels.1,
            expected_levels.1
        );
    }

    fn source_block(config: &Config, frames: usize, block: usize) -> Vec<Vec<f32>> {
        let threshold = config.curve.threshold();
        let identity_edge = match config.curve {
            Curve::Compressor { knee, .. } => threshold - knee.max(0.0) * 0.5,
            Curve::Expander { ratio, knee, .. } => {
                threshold + dsp::expander_knee(ratio, knee) * 0.5
            }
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

    /// What the block path makes of one level.
    fn gain_of(prepared: PreparedCurve, level: f32) -> f32 {
        let mut levels = [level];
        prepared.gains(&mut levels, &mut Peak::new());
        levels[0]
    }

    #[test]
    fn expander_identity_boundary_tracks_the_effective_knee_with_its_guard() {
        let threshold = -30.0;
        for ratio in [1.0, 2.0, 20.0, dsp::INFINITE_RATIO, f32::INFINITY] {
            for knee in [-6.0f32, 0.0, 12.0] {
                for range in [0.0, 60.0, 144.0] {
                    let curve = Curve::Expander {
                        threshold,
                        ratio,
                        knee,
                        range,
                    };
                    let prepared = PreparedCurve::new(curve);
                    let edge = if ratio >= dsp::INFINITE_RATIO {
                        threshold
                    } else {
                        threshold + knee.max(0.0) * 0.5
                    };
                    let identity = ratio == 1.0 || range == 0.0;
                    assert_eq!(
                        prepared.unity.contains(dsp::from_db(edge)),
                        identity,
                        "the threshold stays on the guarded scalar path: {curve:?}"
                    );
                    assert!(
                        prepared
                            .unity
                            .contains(dsp::from_db(edge + 2.0 * FAST_PATH_GUARD_DB))
                    );
                    for input in [
                        threshold - 7.0,
                        threshold - 0.01,
                        threshold,
                        threshold + 0.01,
                        edge - 0.01,
                        edge,
                        edge + 0.01,
                    ] {
                        let level = dsp::from_db(input);
                        let input_db = dsp::to_db(level);
                        let expected = dsp::from_db(curve.out_db(input_db) - input_db);
                        let actual = gain_of(prepared, level);

                        if expected == 1.0 || expected == 0.0 {
                            assert_eq!(actual, expected, "{curve:?} at {input}");
                        } else {
                            assert!(
                                (actual / expected).log2().abs() * 6.0206 <= MATCH_DB,
                                "{curve:?} at {input}: {actual} != {expected}"
                            );
                        }
                    }
                }
            }
        }
    }

    /// The polynomial logarithm is a few bits off the library one, which is
    /// nothing on a slope and the whole range on a step. Levels a few bits
    /// either side of a gate's threshold still land where the exact path puts
    /// them.
    #[test]
    fn a_gate_decides_its_threshold_on_the_exact_logarithm() {
        for step in 0..400 {
            let threshold = -80.0 + step as f32 * 0.1999;
            let curve = Curve::Expander {
                threshold,
                ratio: dsp::INFINITE_RATIO,
                knee: 0.0,
                range: 60.0,
            };
            let prepared = PreparedCurve::new(curve);
            let at = dsp::from_db(threshold).to_bits();

            for bits in at - 32..=at + 32 {
                let level = f32::from_bits(bits);
                let input_db = dsp::to_db(level);
                let open = curve.out_db(input_db) == input_db;
                let gain = gain_of(prepared, level);

                assert_eq!(gain == 1.0, open, "{level} against {threshold} dB");
            }
        }
    }

    #[test]
    fn instantaneous_expander_processing_matches_the_scalar_curve_at_gate_boundaries() {
        for ratio in [2.0, dsp::INFINITE_RATIO] {
            for knee in [0.0, 12.0] {
                let config = Config {
                    curve: Curve::Expander {
                        threshold: -30.0,
                        ratio,
                        knee,
                        range: 60.0,
                    },
                    ..Config::default()
                };
                let mut shaper = Shaper::default();
                for block in 0..3 {
                    let source = source_block(&config, 64, block);
                    let mut actual = source.clone();
                    let mut reference = ReferenceShaper::default();
                    let mut expected = source;
                    let actual_levels = process(&mut shaper, &config, &mut actual);
                    let expected_levels = reference.process(&config, &mut expected);
                    assert_matches(
                        &actual,
                        &expected,
                        actual_levels,
                        expected_levels,
                        &format!("ratio={ratio}, knee={knee}, block={block}"),
                    );
                }
            }
        }
    }

    #[test]
    fn optimized_process_matches_the_scalar_path_across_all_modes() {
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

                            assert_matches(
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
