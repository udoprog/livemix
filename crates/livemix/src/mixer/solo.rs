//! The solo cue: what a monitor hears while anything is soloed.
//!
//! Solo is a *cue bus*, not a change to the mix. A soloed strip goes on feeding
//! everything it normally feeds; a copy of it is summed here, and every output
//! port designated a monitor carries this instead of whatever is normally routed
//! into it, for as long as anything is soloed. Nothing else in the graph moves,
//! which is what makes solo safe to press on a running mixer.
//!
//! That is one of two answers to "where do I hear it", and the other one is not
//! here at all. Solo *in place* pulls down everything that was not soloed, in
//! the mix itself, which is the only thing that works on a desk with one pair of
//! speakers and nowhere to put a monitor. It is applied in
//! [`super::Dynamics::advance`], folded into each strip's own fader, so that
//! every route, meter and chain downstream sees it without knowing solo exists —
//! and so that it ramps. Nothing of it reaches this file except the number:
//! [`SoloBus::in_place_dim`] is what the strips are handed.
//!
//! Which of the two is in force is settled on the control plane, so
//! [`SoloBus::routing`] is a decision rather than a question — the audio thread
//! never has to ask whether a monitor exists.
//!
//! The cue is stereo, whatever is fed into it and whatever it is delivered to. A
//! mono source is spread across both sides by [`ChannelMap::fold`], the same
//! natural fold every route through a bus takes, so a cue answers the layout
//! question the same way the mix does. Coming back out is the one place it does
//! not: the width being folded there is the cue's own, not the signal's, so a
//! mono monitor *averages* the two sides rather than summing them. Summing is
//! right for a bus, whose width is a decision about the mix; here it would only
//! give back a mono strip at twice the level it was soloed at.

use api::{ChannelMap, Insertion, MAX_CHANNELS, SoloRouting};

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
    /// Which of the two things a solo does here, with [`api::SoloMode::Auto`]
    /// already resolved against whether anything is a monitor.
    ///
    /// Settled on the control plane, in `audio_backend`, because the answer
    /// changes only when the configuration or the set of monitors does — and
    /// because a cycle that had to go looking for a monitor before it could
    /// decide what a fader means would be asking a control-plane question from
    /// the audio thread.
    pub(crate) routing: SoloRouting,
    /// The linear gain the material that was *not* soloed is left at: the
    /// monitor's own mix under the cue, or every un-soloed strip in place. Zero
    /// by default, which is what both did before there was a setting.
    pub(crate) dim: f32,
    /// The linear gain the cue is delivered to a monitor at. Unity by default.
    ///
    /// Only meaningful in cue mode: in place, a soloed strip is heard at the
    /// level it is mixed at, and there is no separate copy to trim.
    pub(crate) level: f32,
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
    ///
    /// Unity unless an in-place solo is actually engaged, so a mixer that is not
    /// soloing — and every mixer with a monitor to carry the cue — is untouched
    /// by the whole feature.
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
    ///
    /// An in-place solo deliberately does not also hijack monitors — the mix has
    /// already moved, and doing both would be two answers to one question — so
    /// there is nothing for the cue to carry and it is not summed at all. That
    /// is what makes in-place cost nothing beyond the dim already folded into
    /// each fader.
    #[inline]
    pub(crate) fn cues(&self) -> bool {
        self.active && !self.routing.is_in_place()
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
    ///
    /// The same question [`super::Analysis::taps`] answers for a meter, asked of
    /// the same four points as a strip is walked, so a solo tap and a meter tap
    /// resolve identically and a stage the cue does not read from costs a
    /// comparison.
    #[inline]
    pub(crate) fn taps(&self, at: Insertion) -> bool {
        self.cues()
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

    /// Deliver the cue into one monitor's channels, over whatever was mixed into
    /// them.
    ///
    /// What happens to that mix is [`SoloBus::dim`]: all the way down by
    /// default, which is the whole of "existing routes are ignored while
    /// soloing" — the mix that reached this port is simply not what it is
    /// carrying right now. Anything above silence leaves it audible underneath,
    /// which is the other way a console offers to listen: the cue *over* the
    /// mix rather than instead of it.
    ///
    /// The dim is not ramped, unlike every other gain in the mixer. It only ever
    /// changes when solo engages or releases, and at that moment the cue arrives
    /// or leaves as a step regardless — a monitor swapping between two entirely
    /// different signals is what the feature *is*, and interpolating one of the
    /// two halves of that would not make it a crossfade.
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
