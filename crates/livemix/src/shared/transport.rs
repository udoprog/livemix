//! The playhead, as the audio thread and the control plane share it.
//!
//! Split in two on purpose, because the two halves are owned by opposite ends:
//!
//! - **What the transport is doing** — rolling, armed, and which seek it is on —
//!   is written by the control plane and read once per cycle, exactly as every
//!   fader's [`AtomicState`] is.
//! - **Where the playhead has got to** is written by the audio thread, because
//!   it is the only thing that knows how many frames went past, and read by
//!   everyone else.
//!
//! Nothing here is persisted. A stored playhead would be a mixer that comes back
//! mid-take with nothing to say why; see [`api::TransportState`].
//!
//! [`AtomicState`]: super::AtomicState

use std::sync::atomic::{AtomicU64, Ordering};

const PLAYING_BIT: u64 = 1 << 32;
const RECORDING_BIT: u64 = 1 << 33;
const ARMED_BIT: u64 = 1 << 34;

/// The lock-free transport, shared between the audio thread and everyone else.
#[derive(Debug, Default)]
pub(crate) struct Transport {
    /// `playing`, `recording` and the seek generation, packed so the three are
    /// always read as one snapshot. A transport seen rolling with the previous
    /// generation would be a cycle of audio played from the wrong place.
    flags: AtomicU64,
    /// Where a seek asked the playhead to go.
    ///
    /// Read only when the generation in `flags` has moved, which is what makes
    /// the pair race-free without a lock: the writer stores this first and the
    /// generation second with [`Ordering::Release`], and the reader loads the
    /// generation with [`Ordering::Acquire`] before this. A generation the
    /// reader has already seen means this is stale and is not read at all.
    seek: AtomicU64,
    /// Where the playhead actually is. Written by the audio thread once a cycle.
    ///
    /// `Relaxed` on both sides, like every meter here: only the latest value
    /// matters, and a reader one cycle behind is a playhead drawn 1.3 ms late.
    position: AtomicU64,
    /// Where the current pass began.
    ///
    /// The control plane's, written on the edge into rolling and read on the way
    /// out of it — which is the whole of what "return to start position on stop"
    /// needs. Not the audio thread's business: it is a place to go back to
    /// rather than anything about the cycle in progress.
    mark: AtomicU64,
}

impl Transport {
    /// Ask the transport to roll, or to stop.
    ///
    /// Recording implies rolling and is not checked here: the one place that
    /// decides what a [`api::TransportCommand`] means is `SharedState`, and a
    /// second opinion in this type would be a rule that could disagree with it.
    pub(crate) fn set_running(&self, playing: bool, recording: bool) {
        self.update(|bits| {
            let mut bits = bits & !(PLAYING_BIT | RECORDING_BIT);

            if playing {
                bits |= PLAYING_BIT;
            }

            if recording {
                bits |= RECORDING_BIT;
            }

            bits
        });
    }

    /// Arm the transport for recording, or disarm it.
    ///
    /// **A mode, not a state**: it says what pressing play *will* do, and it
    /// survives stopping, starting and seeking. That is the arrangement a desk
    /// has — you arm, then you roll, and you stop and roll again without arming
    /// each time — and it is why the audio thread never sees it. What reaches
    /// the audio thread is `recording`, which is this and rolling together, and
    /// is worked out on the control plane by `SharedState::set_transport`.
    pub(crate) fn set_armed(&self, armed: bool) {
        self.update(|bits| {
            let mut bits = bits & !ARMED_BIT;

            if armed {
                bits |= ARMED_BIT;
            }

            bits
        });
    }

    /// Change the flag word, **as one read-modify-write**.
    ///
    /// Every writer here changes some bits and carries the rest across, and the
    /// writers are not serialized: `SharedState::set_transport` is called from
    /// every websocket task on a multithreaded runtime, so two browsers pressing
    /// transport buttons in the same instant are two writers. A load, a modify
    /// and a store is then a classic lost update — one presses play while the
    /// other arms, and the second writes back a word without the playing bit, so
    /// the transport stops with nothing anywhere saying why.
    ///
    /// Worse for the seek generation, which is carried across by both of the
    /// above: a `set_running` that reverted it would read to the audio thread as
    /// *another* generation change, and re-adopt a stale seek — the playhead
    /// audibly jumping back.
    ///
    /// `AcqRel` on success for the reason the plain store was `Release`: the
    /// seek position is written before the flags and has to be visible to
    /// anything that sees the new generation.
    fn update(&self, change: impl Fn(u64) -> u64) {
        let _ = self
            .flags
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |bits| {
                Some(change(bits))
            });
    }

    /// Note where the pass that is about to start begins.
    pub(crate) fn mark(&self, position: u64) {
        self.mark.store(position, Ordering::Relaxed);
    }

    /// Move the playhead, and say that it moved.
    ///
    /// The generation is what tells the audio thread that everything already
    /// read ahead into a playback buffer is no longer what is wanted. Bumped by
    /// this and by nothing else, so a transport that merely started and stopped
    /// never throws away audio it could have kept.
    ///
    /// The position is stored *before* the generation, and released with it. See
    /// [`Self::seek`].
    pub(crate) fn seek(&self, position: u64) {
        self.seek.store(position, Ordering::Relaxed);

        // **And where the playhead now is, said at once.**
        //
        // `position` is the audio thread's counter, and it is the audio thread
        // that will set it to this on the cycle after it adopts the seek. The
        // trouble is what is reported in between: the generation moves *here*,
        // synchronously, and a browser watching the generation to know when its
        // own seek has been answered settles on the very first frame carrying
        // the new one — which is a frame the audio thread has not acted on yet,
        // and so still says where the playhead was. The playhead jumped, snapped
        // back to where it came from, and jumped again a cycle later.
        //
        // A second writer to a `Relaxed` `u64` is exactly what this field's own
        // rule allows: only the latest value matters, and a reader one cycle
        // behind is a playhead drawn 1.3 ms late. What is left is a cycle
        // already in flight publishing where it got to, which the next one
        // corrects — the same one-cycle window everything else here has.
        //
        // It is also what makes a seek mean anything at all on a server with no
        // audio thread running (`--without-audio`, and every browser test):
        // nothing would otherwise ever move the playhead off zero.
        self.position.store(position, Ordering::Relaxed);

        // The flags are carried across unchanged: a seek while rolling keeps
        // rolling, which is what dragging the playhead during playback has to
        // do. Whether a seek *ends a take* is the control plane's answer, not
        // this one's.
        //
        // One read-modify-write, so a seek and a transport button pressed at the
        // same instant cannot lose each other; see [`Self::update`].
        self.update(|bits| {
            let generation = (bits as u32).wrapping_add(1);
            (bits & !0xffff_ffff) | u64::from(generation)
        });
    }

    /// What the transport is doing, and where it has got to.
    ///
    /// The position comes from the audio thread's own counter rather than from
    /// whatever a seek last asked for, so a reader is told where the playhead
    /// *is* rather than where it was last sent.
    pub(crate) fn load(&self) -> api::TransportState {
        let bits = self.flags.load(Ordering::Acquire);

        api::TransportState {
            playing: bits & PLAYING_BIT != 0,
            recording: bits & RECORDING_BIT != 0,
            armed: bits & ARMED_BIT != 0,
            position: self.position.load(Ordering::Relaxed),
            mark: self.mark.load(Ordering::Relaxed),
            generation: bits as u32,
        }
    }

    /// The audio thread's view: what to do, and where to jump to if a seek has
    /// happened since it last looked.
    ///
    /// `Some(position)` is a seek this caller has not adopted yet. Answering it
    /// once is the whole handshake: the caller is the only reader, so a
    /// generation it has been told about is one it has acted on.
    pub(crate) fn poll(&self, generation: &mut u32) -> (Running, Option<u64>) {
        let bits = self.flags.load(Ordering::Acquire);

        let running = Running {
            playing: bits & PLAYING_BIT != 0,
            recording: bits & RECORDING_BIT != 0,
        };

        let seen = bits as u32;

        if seen == *generation {
            return (running, None);
        }

        *generation = seen;
        (running, Some(self.seek.load(Ordering::Relaxed)))
    }

    /// Publish where the playhead has got to. Audio thread only.
    #[inline]
    pub(crate) fn publish(&self, position: u64) {
        self.position.store(position, Ordering::Relaxed);
    }
}

/// What the transport is doing, as the audio thread reads it.
///
/// Without the position, which the audio thread owns, and without the
/// generation, which [`Transport::poll`] has already resolved into an answer.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Running {
    pub(crate) playing: bool,
    pub(crate) recording: bool,
}

impl Running {
    /// Whether a track armed on an armed strip is capturing right now.
    #[inline]
    pub(crate) fn captures(&self) -> bool {
        self.playing && self.recording
    }
}

#[cfg(test)]
mod tests {
    use super::{Running, Transport};

    #[test]
    fn a_seek_is_answered_once() {
        let transport = Transport::default();

        // Where a fresh reader starts, which is what `Processor` does.
        let mut generation = 0;

        assert_eq!(transport.poll(&mut generation).1, None, "nothing to adopt");

        transport.seek(48_000);
        assert_eq!(transport.poll(&mut generation).1, Some(48_000));

        // Asked a second time it is already adopted, which is what keeps the
        // audio thread from throwing away what it read ahead every cycle.
        assert_eq!(transport.poll(&mut generation).1, None);
    }

    /// Two seeks to the same place are two seeks. A generation rather than a
    /// compared position is what makes that expressible.
    #[test]
    fn the_same_position_twice_is_two_seeks() {
        let transport = Transport::default();
        let mut generation = 0;

        transport.seek(1024);
        assert_eq!(transport.poll(&mut generation).1, Some(1024));

        transport.seek(1024);
        assert_eq!(transport.poll(&mut generation).1, Some(1024));
    }

    /// A seek while rolling keeps rolling: dragging the playhead during
    /// playback moves where it is, not whether it is moving.
    #[test]
    fn a_seek_leaves_the_transport_running() {
        let transport = Transport::default();
        transport.set_running(true, true);
        transport.seek(96_000);

        let mut generation = 0;
        let (running, seek) = transport.poll(&mut generation);

        assert_eq!(
            running,
            Running {
                playing: true,
                recording: true
            }
        );
        assert_eq!(seek, Some(96_000));
    }

    /// **A seek is reported the moment it is asked for**, and the generation
    /// beside it moves with it.
    ///
    /// This used to assert the opposite — that a seek the audio thread had not
    /// reached read back as not yet arrived — and that is the bug it now guards.
    /// The generation is what a browser watches to know its own seek has been
    /// answered, and it moves *here*, synchronously: so the first frame carrying
    /// the new generation was one the audio thread had not acted on, still
    /// saying where the playhead had been. The playhead jumped to where it was
    /// sent, snapped back to where it came from, and jumped again a cycle later.
    ///
    /// The two have to move together or neither is worth anything. What the
    /// audio thread's own counter says is then where it has *got to* while
    /// rolling, which is what [`Transport::publish`] is for, and it converges
    /// within a cycle.
    #[test]
    fn a_seek_is_where_the_playhead_is_at_once() {
        let transport = Transport::default();
        let before = transport.load().generation;

        transport.seek(48_000);

        let after = transport.load();
        assert_eq!(after.position, 48_000, "the seek is where it is");
        assert_ne!(after.generation, before, "and it says that it moved");

        // And the audio thread goes on saying where it has got to, which is the
        // only thing that moves the playhead while a pass is rolling.
        transport.publish(50_000);
        assert_eq!(transport.load().position, 50_000);
    }

    #[test]
    fn starting_and_stopping_keeps_what_was_read_ahead() {
        let transport = Transport::default();
        let mut generation = 0;

        transport.set_running(true, false);
        assert_eq!(transport.poll(&mut generation).1, None);

        transport.set_running(false, false);
        assert_eq!(transport.poll(&mut generation).1, None);
    }
}
