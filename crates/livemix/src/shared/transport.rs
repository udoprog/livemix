//! The playhead, as the audio thread and the control plane share it.

use std::sync::atomic::{AtomicU64, Ordering};

const PLAYING_BIT: u64 = 1 << 32;
const RECORDING_BIT: u64 = 1 << 33;
const ARMED_BIT: u64 = 1 << 34;

/// The lock-free transport, shared between the audio thread and everyone else.
#[derive(Debug, Default)]
pub(crate) struct Transport {
    flags: AtomicU64,
    seek: AtomicU64,
    position: AtomicU64,
    mark: AtomicU64,
}

impl Transport {
    /// Ask the transport to roll, or to stop.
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
    pub(crate) fn seek(&self, position: u64) {
        self.seek.store(position, Ordering::Relaxed);

        self.position.store(position, Ordering::Relaxed);

        self.update(|bits| {
            let generation = (bits as u32).wrapping_add(1);
            (bits & !0xffff_ffff) | u64::from(generation)
        });
    }

    /// What the transport is doing, and where it has got to.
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

        let mut generation = 0;

        assert_eq!(transport.poll(&mut generation).1, None, "nothing to adopt");

        transport.seek(48_000);
        assert_eq!(transport.poll(&mut generation).1, Some(48_000));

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
    #[test]
    fn a_seek_is_where_the_playhead_is_at_once() {
        let transport = Transport::default();
        let before = transport.load().generation;

        transport.seek(48_000);

        let after = transport.load();
        assert_eq!(after.position, 48_000, "the seek is where it is");
        assert_ne!(after.generation, before, "and it says that it moved");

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
