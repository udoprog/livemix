//! The solo cue: what a monitor hears while anything is soloed.
//!
//! Solo is a *cue bus*, not a change to the mix. A soloed strip goes on feeding
//! everything it normally feeds; a copy of it is summed here, and every output
//! port designated a monitor carries this instead of whatever is normally routed
//! into it, for as long as anything is soloed. Nothing else in the graph moves,
//! which is what makes solo safe to press on a running mixer.
//!
//! The cue is stereo, whatever is fed into it and whatever it is delivered to. A
//! mono source is spread across both sides by [`ChannelMap::fold`], the same
//! natural fold every route through a bus takes, so a cue answers the layout
//! question the same way the mix does. Coming back out is the one place it does
//! not: the width being folded there is the cue's own, not the signal's, so a
//! mono monitor *averages* the two sides rather than summing them. Summing is
//! right for a bus, whose width is a decision about the mix; here it would only
//! give back a mono strip at twice the level it was soloed at.

use api::{ChannelMap, Insertion, MAX_CHANNELS};

use crate::audio_math as math;

use super::Scratch;

/// The cue mix for one cycle.
pub(crate) struct SoloBus {
    /// The cue, always [`MAX_CHANNELS`] wide.
    pub(crate) scratch: Scratch,
    /// Where a soloed strip is tapped, from the `solo` config row.
    pub(crate) insertion: Insertion,
    /// Whether the cue is heard through a mute. See [`api::SoloConfig`].
    pub(crate) ignores_mute: bool,
    /// Whether anything is soloed at all.
    ///
    /// Decided once per cycle, in `advance_dynamics`, before any audio is
    /// touched: a monitor has to know whether it is carrying the cue *before*
    /// the mix reaches it, and a strip that is soloed part-way through a cycle
    /// would otherwise be heard on one monitor and not the next.
    ///
    /// A cue that nothing actually feeds — a soloed port that lost its format,
    /// a soloed bus that is fully muted — is still the cue, and the monitor
    /// carries that silence. Solo is engaged, and that is what it sounds like;
    /// falling back to the normal routing would be the monitor answering a
    /// question nobody asked.
    pub(crate) active: bool,
}

impl Default for SoloBus {
    #[inline]
    fn default() -> Self {
        Self {
            scratch: Scratch::preallocated(),
            insertion: Insertion::default(),
            ignores_mute: true,
            active: false,
        }
    }
}

impl SoloBus {
    /// Start a cycle with an empty cue. Costs nothing while nothing is soloed:
    /// the buffers are only sized when there is something to put in them.
    #[inline]
    pub(crate) fn begin(&mut self, duration: usize) {
        if !self.active {
            self.scratch.len = 0;
            return;
        }

        self.scratch.begin(MAX_CHANNELS, duration);
    }

    /// Sum one channel of a soloed strip into the cue, ramped across the block
    /// exactly as every other gain in the mixer is.
    ///
    /// `channels` is how wide the source is, which is what decides where a
    /// single channel of it lands: a mono strip reaches both sides of the cue, a
    /// stereo one keeps its sides apart.
    #[inline]
    pub(crate) fn feed(
        &mut self,
        channel: usize,
        channels: usize,
        block: &[f32],
        start: f32,
        end: f32,
    ) {
        if !self.active {
            return;
        }

        let delivery = ChannelMap::fold(channels, MAX_CHANNELS);

        for d in 0..self.scratch.len {
            if !delivery.get(channel, d) {
                continue;
            }

            let Some(out) = self.scratch.channels.get_mut(d) else {
                continue;
            };

            math::add_ramp(out, block, start, end);
        }
    }

    /// Whether this tap sits where the cue is taken from.
    ///
    /// The same question [`super::Analysis::taps`] answers for a meter, asked of
    /// the same four points as a strip is walked, so a solo tap and a meter tap
    /// resolve identically and a stage the cue does not read from costs a
    /// comparison.
    #[inline]
    pub(crate) fn taps(&self, at: Insertion) -> bool {
        self.active
            && self.insertion.is_post_fader() == at.is_post_fader()
            && self.insertion.has_effects() == at.has_effects()
    }

    /// The scale a tap applies given the fader `gain` of what is being tapped:
    /// a post-fader cue includes the fader, a pre-fader cue does not.
    ///
    /// The counterpart of [`super::Analysis::tap`], and for the same reason:
    /// where the faded signal is never written anywhere, the cue folds the fader
    /// in as it accumulates rather than materializing a copy of it.
    #[inline]
    pub(crate) fn tap(&self, gain: f32) -> f32 {
        if self.insertion.is_post_fader() {
            gain
        } else {
            1.0
        }
    }

    /// Deliver the cue into one monitor's channels, replacing whatever was
    /// mixed into them.
    ///
    /// Replacing rather than adding is the whole of "existing routes are ignored
    /// while soloing": the mix that reached this port is simply not what it is
    /// carrying right now.
    pub(crate) fn deliver(&self, channels: &mut [super::PortChannel]) {
        let count = channels.len();
        let delivery = ChannelMap::fold(self.scratch.len, count);

        for (d, c) in channels.iter_mut().enumerate() {
            c.buffer.fill(0.0);

            if !c.active {
                continue;
            }

            // The cue is always stereo, whatever was fed into it, so a mono
            // monitor is folding a width the cue chose rather than one the
            // signal has. Summing there would hand back a mono strip — spread
            // across both sides on the way in — at twice the level it was
            // soloed at, a gain the cue invented in passing. Averaging is what
            // makes a round trip through the cue's own width inaudible, and it
            // is the ordinary mono downmix for a source that really is stereo.
            let sources = (0..self.scratch.len)
                .filter(|&s| delivery.get(s, d))
                .count();

            if sources == 0 {
                continue;
            }

            let gain = 1.0 / sources as f32;

            for s in (0..self.scratch.len).filter(|&s| delivery.get(s, d)) {
                let Some(block) = self.scratch.get(s) else {
                    continue;
                };

                math::add_ramp(&mut c.buffer, block, gain, gain);
            }
        }
    }
}
