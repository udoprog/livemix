//! The machinery a compressor and an expander share.
//!
//! Both are the same processor with a different static curve: follow a level,
//! ask the curve what that level should come out as, and apply the difference.
//! Keeping that in one place is what guarantees the two behave identically
//! everywhere they are meant to — detector sourcing, stereo linking, the shape
//! of the attack and release, what gets reported to the visualization.
//!
//! The gain is computed for the whole block before any of it is applied. That
//! costs one extra pass and buys two things: the detector can read the audio
//! input without the borrow ever overlapping the write, and a sidechain send —
//! when one is eventually routed — slots in as just a different place to read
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
#[derive(Default)]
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
            gain.clear();
            gain.resize(ctx.frames, 1.0);
        }

        // A patched send is a control signal and is read as one; with nothing
        // patched the plugin detects off its own audio input, which is what
        // makes the sidechain optional rather than required.
        let (peak_input_db, peak_output_db) = match aux.get(dsp::INPUT_SIDECHAIN) {
            Control::External(signal) => {
                self.compute(config, detector_channels, |channel, index| {
                    sample_of(&signal, channel, index)
                })
            }
            Control::Internal => self.compute(config, detector_channels, |channel, index| {
                audio
                    .get(channel)
                    .and_then(|block| block.get(index))
                    .copied()
                    .unwrap_or(0.0)
            }),
        };

        levels.set(peak_input_db, peak_output_db);

        for channel in 0..channels {
            let source = if config.linked { 0 } else { channel };

            let Some(gain) = self.gain.get(source) else {
                continue;
            };

            let Some(block) = audio.get_mut(channel) else {
                continue;
            };

            for (s, g) in block.iter_mut().zip(gain.iter()) {
                *s *= g * config.makeup;
            }
        }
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
        let threshold = config.curve.threshold();

        let mut peak_input_db = dsp::SILENCE_DB;
        let mut peak_output_db = dsp::SILENCE_DB;

        for channel in 0..detector_channels {
            let Some(gain) = self.gain.get_mut(channel) else {
                continue;
            };

            let follower = &mut self.followers[channel];
            let hold = &mut self.hold[channel];

            for (index, gain) in gain.iter_mut().enumerate() {
                // Linked detection watches whichever side is louder, so the pair
                // is turned down by what the pair is actually doing.
                let sample = if config.linked {
                    let mut peak = 0.0f32;

                    for c in 0..MAX_CHANNELS {
                        peak = peak.max(detect(c, index).abs());
                    }

                    peak
                } else {
                    detect(channel, index)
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
                        // Held open: the curve is ignored for as long as the
                        // hold lasts, so a gate does not chatter on a signal
                        // hovering at its threshold.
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

        (peak_input_db, peak_output_db)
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
