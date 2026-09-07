//! The solo cue: what a monitor hears while anything is soloed.

use api::{ChannelMap, Insertion, MAX_CHANNELS};

use crate::audio_math as math;

use super::Scratch;

/// The cue mix for one cycle.
pub(crate) struct SoloBus {
    pub(crate) scratch: Scratch,
    rendered: Scratch,
    pub(crate) insertion: Insertion,
    pub(crate) has_monitor: bool,
    pub(crate) level: f32,
    pub(crate) active: bool,
}

impl Default for SoloBus {
    #[inline]
    fn default() -> Self {
        Self {
            scratch: Scratch::preallocated(),
            rendered: Scratch::preallocated(),
            insertion: Insertion::default(),
            has_monitor: false,
            level: 1.0,
            active: false,
        }
    }
}

impl SoloBus {
    /// Start a cycle with an empty cue. Costs nothing while nothing is being
    /// cued: the buffers are only sized when there is something to put in them.
    #[inline]
    pub(crate) fn begin(&mut self, duration: usize) {
        if !self.cues() {
            self.scratch.len = 0;
            return;
        }

        self.scratch.begin(MAX_CHANNELS, duration);
    }

    /// Whether any selected strip is being listened to this cycle.
    #[inline]
    pub(crate) fn cues(&self) -> bool {
        self.active
    }

    /// Sum one channel of a soloed strip into the cue, ramped across the block
    /// exactly as every other gain in the mixer is.
    #[inline]
    pub(crate) fn feed(
        &mut self,
        channel: usize,
        channels: usize,
        block: &[f32],
        start: f32,
        end: f32,
    ) {
        if !self.cues() {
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
    #[inline]
    pub(crate) fn taps(&self, at: Insertion) -> bool {
        self.cues()
            && self.insertion.is_post_fader() == at.is_post_fader()
            && self.insertion.has_effects() == at.has_effects()
    }

    /// The scale a tap applies given the fader `gain` of what is being tapped:
    /// a post-fader cue includes the fader, a pre-fader cue does not.
    #[inline]
    pub(crate) fn tap(&self, gain: f32) -> f32 {
        if self.insertion.is_post_fader() {
            gain
        } else {
            1.0
        }
    }

    /// Fold one device channel without overwriting its strip's normal buffer.
    /// The scratch is reused only after the transport has copied the samples.
    pub(crate) fn deliver(
        &mut self,
        channel: usize,
        count: usize,
        audible: bool,
        duration: usize,
    ) -> &[f32] {
        self.rendered.begin(1, duration);
        let delivery = ChannelMap::fold(self.scratch.len, count);
        if audible && let Some(out) = self.rendered.channels.first_mut() {
            let sources = (0..self.scratch.len)
                .filter(|&s| delivery.get(s, channel))
                .count();
            let gain = self.level / sources.max(1) as f32;
            for s in (0..self.scratch.len).filter(|&s| delivery.get(s, channel)) {
                let Some(block) = self.scratch.get(s) else {
                    continue;
                };
                math::add_ramp(out, block, gain, gain);
            }
        }
        self.rendered.get(0).unwrap_or(&[])
    }
}
