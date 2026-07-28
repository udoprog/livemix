//! Copies of the signals a keyed plugin detects from.
//!
//! A detector fed from elsewhere needs to read another strip while the strip it
//! is running on is held mutably, which the borrow checker will not allow and
//! which no amount of restructuring makes pleasant. So each distinct link
//! anything is actually keyed by is resolved once per cycle into a copy, and
//! every chain reads the copy.
//!
//! Nothing is copied unless something is keyed, which is the usual case. The set
//! is established on the control plane by [`Sidechains::want`] as chains are
//! attached, so the audio thread only ever walks links it already knows it
//! needs. Two plugins keyed the same way share one copy, since the copy is of
//! the *link* and not of the plugin.
//!
//! ## When the copy is taken, and what that costs
//!
//! A link names a point on the source strip, and three of the four points only
//! exist once that strip's own chains have run ([`InputPort::source_block`]).
//! So the copy is taken at the end of the input pass, after every input port has
//! been walked — which settles the order for two of the three kinds of consumer
//! and not for the third:
//!
//! - A **bus** chain and an **output port** chain both run later in the cycle,
//!   so they read this cycle's copy, at exactly the point the link names.
//! - An **input port** chain has already run by then, so it reads the copy taken
//!   at the end of the *previous* cycle — one block late.
//!
//! That last case is a real cost and is stated rather than hidden. It is one
//! block, deterministically, however deep the graph: a detector's attack is
//! measured in milliseconds and a block is 1.3 ms at 64 frames, though it is 21
//! ms at 1024, which is a late duck rather than a wrong one. The alternative is
//! ordering the input walk by who keys whom, which no longer works the moment
//! two ports are keyed off each other.
//!
//! Because of that, copies are deliberately **not** cleared between cycles: a
//! consumer that runs before the capture is *meant* to see the previous one.
//!
//! ## A link that cannot be resolved is silence
//!
//! A source that has gone away, or that is not being fed this cycle, hands the
//! detector a block of zeros rather than nothing at all. Only an *unkeyed*
//! plugin detects off its own input. Any other answer would make a link that
//! cannot be resolved indistinguishable from no link, so a gate keyed off a
//! microphone that is not running would open on whatever it happens to be
//! sitting on — the opposite of what the routing asked for, and silently.

use api::{MAX_CHANNELS, Sidechain};

use crate::audio_math as math;
use crate::plugins::Signal;

use super::buffers::Scratch;
use super::port::InputPort;

/// The links something is keyed by, and the most recent copy of each.
#[derive(Default)]
pub(crate) struct Sidechains {
    /// Which link each copy holds. Parallel to `scratch`.
    wanted: Vec<Sidechain>,
    scratch: Vec<Scratch>,
}

impl Sidechains {
    /// Whether anything at all is keyed, which is what lets the capture be
    /// skipped outright in the overwhelmingly common case.
    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.wanted.is_empty()
    }

    /// Declare the complete set of links anything is keyed by.
    ///
    /// Control plane only: this allocates, and it is where the per-cycle work is
    /// bounded to the links that actually exist.
    pub(crate) fn want(&mut self, links: impl IntoIterator<Item = Sidechain>) {
        self.wanted.clear();

        for link in links {
            if !link.is_keyed() || self.wanted.contains(&link) {
                continue;
            }

            self.wanted.push(link);
        }

        while self.scratch.len() < self.wanted.len() {
            self.scratch.push(Scratch::preallocated());
        }
    }

    /// Resolve every link into a copy of what it names.
    ///
    /// Called once per cycle, at the end of the input pass, when all four of a
    /// source's tap points exist. See this module's header for what that means
    /// for a consumer that has already run.
    pub(crate) fn capture(&mut self, inputs: &[InputPort], duration: usize) {
        for (index, link) in self.wanted.iter().enumerate() {
            let Some(scratch) = self.scratch.get_mut(index) else {
                continue;
            };

            // A source that is gone, or that is not being fed this cycle,
            // delivers **silence** — not nothing.
            //
            // The distinction is the whole behaviour of a broken link. Falling
            // back to the plugin's own input would make a link that cannot be
            // resolved behave exactly like no link at all: a gate keyed off a
            // microphone that is not running would open on the programme it is
            // sitting on, which is the opposite of what was asked for and says
            // nothing about the fact that the key is missing. Silence keeps the
            // gate shut and the ducking lifted, which is what the routing
            // states.
            let Some(source) = inputs.iter().find(|d| d.id == link.port && d.active) else {
                scratch.begin(1, duration);
                continue;
            };

            // A detector reads at the source's own width: it is looking at a
            // level, so there is no destination layout to fold onto except the
            // one the copy is being made at.
            let count = source.channels.len().min(MAX_CHANNELS);
            let delivery = link.channels.resolve(count, count);

            // The fader still has to be folded in for a tap between the fader
            // and the post-fader chain, which is the one point that is never
            // written anywhere; `source_ramp` is what says so.
            let (start, end) = source.source_ramp(link.insertion);

            scratch.begin(count, duration);

            for from in 0..count {
                let Some(block) = source.source_block(link.insertion, from) else {
                    continue;
                };

                for to in 0..count {
                    if !delivery.get(from, to) {
                        continue;
                    }

                    let Some(out) = scratch.channels.get_mut(to) else {
                        continue;
                    };

                    let len = out.len().min(block.len());
                    math::add_ramp(&mut out[..len], &block[..len], start, end);
                }
            }
        }
    }

    /// The most recent copy of one link, for a detector to read.
    ///
    /// `None` means *not keyed*, and nothing else. A link that exists always
    /// answers with a signal, even when the source is gone — see
    /// [`Self::capture`] for why that signal is silence rather than an absence.
    #[inline]
    pub(crate) fn signal(&self, link: Sidechain) -> Option<Signal<'_>> {
        if !link.is_keyed() {
            return None;
        }

        let index = self.wanted.iter().position(|l| *l == link)?;
        let scratch = self.scratch.get(index)?;

        Some(Signal::new(
            scratch.channels[..scratch.len].iter().map(|c| c.as_slice()),
        ))
    }
}
