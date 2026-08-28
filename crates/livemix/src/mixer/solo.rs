//! The solo cue: what a monitor hears while anything is soloed.

use api::{ChannelMap, Insertion, MAX_CHANNELS, SoloRouting};

use crate::audio_math as math;

use super::Scratch;

/// The cue mix for one cycle.
pub(crate) struct SoloBus {
    pub(crate) scratch: Scratch,
    pub(crate) insertion: Insertion,
    pub(crate) ignores_mute: bool,
    pub(crate) routing: SoloRouting,
    pub(crate) dim: f32,
    pub(crate) level: f32,
    pub(crate) active: bool,
}

impl Default for SoloBus {
    #[inline]
    fn default() -> Self {
        Self {
            scratch: Scratch::preallocated(),
            insertion: Insertion::default(),
            ignores_mute: true,
            routing: SoloRouting::default(),
            dim: 0.0,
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

    /// What an in-place solo does to a strip that is neither soloed nor safe,
    /// as a gain to fold into its fader.
    #[inline]
    pub(crate) fn in_place_dim(&self) -> f32 {
        if self.active && self.routing.is_in_place() {
            self.dim
        } else {
            1.0
        }
    }

    /// Whether there is a cue this cycle at all: something is soloed, and the
    /// mode says it is heard on a monitor rather than in the mix.
    #[inline]
    pub(crate) fn cues(&self) -> bool {
        self.active && !self.routing.is_in_place()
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

    /// Deliver the cue into one monitor's channels, over whatever was mixed into
    /// them.
    pub(crate) fn deliver(&self, channels: &mut [super::PortChannel]) {
        let count = channels.len();
        let delivery = ChannelMap::fold(self.scratch.len, count);

        for (d, c) in channels.iter_mut().enumerate() {
            if !c.active {
                c.buffer.fill(0.0);
                continue;
            }

            if self.dim == 0.0 {
                c.buffer.fill(0.0);
            } else if self.dim != 1.0 {
                math::scale(&mut c.buffer, self.dim);
            }

            // The cue is always stereo, whatever was fed into it, so a mono
            // monitor is folding a width the cue chose rather than one the
            // signal has. Summing there would hand back a mono strip, spread
            // across both sides on the way in, at twice the level it was
            // soloed at, a gain the cue invented in passing. Averaging is what
            // makes a round trip through the cue's own width inaudible, and it
            // is the ordinary mono downmix for a source that really is stereo.
            let sources = (0..self.scratch.len)
                .filter(|&s| delivery.get(s, d))
                .count();

            if sources == 0 {
                continue;
            }

            // Cue trim rides along with that fold, so the cue is scaled once on
            // its way out rather than at every point it was fed.
            let gain = self.level / sources as f32;

            for s in (0..self.scratch.len).filter(|&s| delivery.get(s, d)) {
                let Some(block) = self.scratch.get(s) else {
                    continue;
                };

                math::add_ramp(&mut c.buffer, block, gain, gain);
            }
        }
    }
}
