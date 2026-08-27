//! A port livemix listens on rather than mixes: what a control surface sends.
//!
//! A MIDI device in the **Surface** role is not a channel. What arrives on it
//! does not go anywhere in the mix — it moves a fader, arms a learn, presses a
//! mute — so it is read by the cycle and handed to the control plane, and no
//! strip ever sees it.
//!
//! # One ear per device
//!
//! Not one shared port that every surface feeds, because a mapping names the
//! device it listens to and a shared port could say what arrived and never which
//! desk sent it. Two surfaces sending controller 7 on channel 1 is the ordinary
//! case rather than the exotic one — that is what a controller number *is* — so
//! the port is the attribution.
//!
//! # Why it is buffered at all
//!
//! The cycle may not lock anything, and everything worth doing with a control
//! message needs the model: which mappings answer to it, what the control it
//! moves is worth now, whether a learn is armed. So the cycle copies what
//! arrived and the pass *between* cycles — the one already taking those locks to
//! attach ports — drains it. No thread and no queue: the two halves are on one
//! thread, a wakeup apart.

use std::time::Instant;

use api::MidiDeviceId;

use super::{Event, Events, PortIndex};

/// Where the gap between hearing a control message and acting on one is
/// reported, in microseconds.
///
/// **Its own target because it is a measurement rather than a diagnostic**, and
/// because the question it answers -- is MIDI late, and which hop is it late in
/// -- is asked while a desk is being played rather than while it is being
/// debugged:
///
/// ```text
/// RUST_LOG=livemix::midi_latency=debug livemix
/// ```
///
/// What it times is the *second* hop only: the cycle copying into an [`Ear`],
/// and the pass between cycles draining it. The first hop is PipeWire handing
/// MIDI to the cycle at all, which is quantised to the graph's quantum and
/// cannot be seen from in here -- so a small number from this is not a fast
/// desk, it is a desk whose remaining delay is all in front of this point.
pub(crate) const LATENCY_TARGET: &str = "livemix::midi_latency";

/// One control surface's port, and what it has said this cycle.
pub(crate) struct Ear {
    /// Which device this is, which is what a mapping names.
    pub(crate) device: MidiDeviceId,
    /// The transport index of the port carrying it.
    pub(crate) index: PortIndex,
    /// What arrived, waiting for the pass between cycles.
    ///
    /// The same accumulator a channel merges into, which brings the two things
    /// that matter here for free: it is provisioned rather than allocated, and
    /// a device dumping a patch it was never asked for is counted rather than
    /// logged from the audio thread. Offsets are kept because [`Events`] keeps
    /// them; nothing reads one, since a control message's moment is "this
    /// wakeup" and the control plane has no finer clock than that.
    events: Events,
    /// When this cycle's first message arrived, if one has.
    ///
    /// **The first and not the last**, because what is being measured is how
    /// long the oldest thing waiting has waited: a cycle that heard a burst is
    /// one where the earliest message has been sitting longest, and it is the
    /// one a hand is waiting on.
    ///
    /// A `clock_gettime` through the vDSO, taken only when a message actually
    /// arrived and only once per cycle. That is a few tens of nanoseconds on a
    /// cycle that heard something and nothing at all on the overwhelming
    /// majority that did not -- no allocation and no lock, which is what the
    /// audio thread requires of it.
    heard_at: Option<Instant>,
}

impl Ear {
    pub(crate) fn new(device: MidiDeviceId, index: PortIndex) -> Self {
        Self {
            device,
            index,
            events: Events::default(),
            heard_at: None,
        }
    }

    /// Start a cycle. Whatever was not drained is dropped, which is the honest
    /// answer for a control message nobody read: it says where a knob *was*, and
    /// the knob has since moved.
    #[inline]
    pub(crate) fn begin(&mut self) {
        self.events.begin();

        // Dropped with the messages it was timing. A stamp kept across a cycle
        // whose events were thrown away would be measured against a message
        // nobody is going to act on, and would report a delay that never
        // happened to anybody.
        self.heard_at = None;
    }

    /// Take one message off the port.
    #[inline]
    pub(crate) fn hear(&mut self, event: Event<'_>) {
        if self.heard_at.is_none() {
            self.heard_at = Some(Instant::now());
        }

        self.events.push(event);
    }

    /// Hand everything heard to the control plane, in the order it arrived.
    ///
    /// **Only raw MIDI 1.0**, for the reason [`super::notes`] gives: livemix
    /// carries a message's kind through without interpreting it, and a mapping
    /// matches on status bytes. A UMP packet is a different encoding, and one
    /// guessed at would be a fader moving for reasons nobody could reproduce.
    pub(crate) fn drain(&mut self, sink: &mut dyn FnMut(MidiDeviceId, &[u8])) {
        let device = self.device;

        // **How long the oldest message waited between the cycle that heard it
        // and this pass.** The second of MIDI's two hops, and the only one
        // anything downstream can shorten; see [`LATENCY_TARGET`].
        if let Some(heard_at) = self.heard_at.take() {
            tracing::debug!(
                target: LATENCY_TARGET,
                device = ?device,
                waited_us = heard_at.elapsed().as_micros() as u64,
                "Heard in the cycle, acted on between cycles"
            );
        }

        for event in self.events.iter() {
            // **What arrived, before anything decides what to make of it.**
            // Finding out whether a surface is heard at all took building a
            // second livemix with this line in it: every other reading — an
            // active link, a negotiated format, a device in the right role —
            // was true while nothing was arriving. At `trace` it costs nothing
            // until somebody asks, and it is the one question worth being able
            // to ask without a rebuild.
            tracing::trace!(kind = event.kind, data = ?event.data, "heard");

            if event.kind != super::notes::MIDI_1_0 {
                continue;
            }

            sink(device, event.data);
        }

        self.events.begin();
    }

    /// Messages this ear could not hold, and has not reported yet.
    #[inline]
    pub(crate) fn take_dropped(&mut self) -> u32 {
        self.events.take_dropped()
    }
}

/// The port livemix tells one control surface where its controls are on.
///
/// **The [`Ear`]'s mirror, and it is a different feature.** Listening is what a
/// control surface is *for*; telling one is optional per device, because only
/// the hardware knows whether it has anything to move — a motorised fader has
/// to be told or it is wrong the moment the mix moves without it, and a surface
/// that echoes what it sent will fight the mix if it is also driven from it.
///
/// Filled by the pass between cycles and drained by the cycle, which is the ear
/// read backwards and for the same reason: deciding what to say needs the model
/// and a lock, and publishing it needs neither.
pub(crate) struct Mouth {
    /// Which device this speaks to.
    pub(crate) device: MidiDeviceId,
    /// The transport index of the port carrying it.
    pub(crate) index: PortIndex,
    /// What is waiting to go out.
    pub(crate) events: Events,
}

impl Mouth {
    pub(crate) fn new(device: MidiDeviceId, index: PortIndex) -> Self {
        Self {
            device,
            index,
            events: Events::default(),
        }
    }

    /// Queue one raw MIDI 1.0 message.
    ///
    /// At offset zero, always: a control message says where something *is*, and
    /// placing one inside the cycle would be pretending to a precision the thing
    /// it is answering — a fader dragged by a hand — does not have.
    pub(crate) fn tell(&mut self, data: &[u8]) {
        self.events.push(Event {
            offset: 0,
            kind: super::notes::MIDI_1_0,
            data,
        });
    }
}

#[cfg(test)]
mod tests {
    use api::MidiDeviceId;

    use super::{Ear, Event, PortIndex};
    use crate::mixer::notes::MIDI_1_0;

    fn ear() -> Ear {
        Ear::new(MidiDeviceId::new(7), PortIndex::new(3))
    }

    fn heard(ear: &mut Ear) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        ear.drain(&mut |_, data| out.push(data.to_vec()));
        out
    }

    /// What arrived comes back once, in order, and is gone afterwards. Twice
    /// would be a knob that moved twice, which on a mapping in a relative mode
    /// is a fader that goes twice as far.
    #[test]
    fn what_is_heard_is_said_once() {
        let mut ear = ear();
        ear.begin();

        ear.hear(Event {
            offset: 0,
            kind: MIDI_1_0,
            data: &[0xb0, 7, 64],
        });

        ear.hear(Event {
            offset: 32,
            kind: MIDI_1_0,
            data: &[0xb0, 7, 65],
        });

        assert_eq!(heard(&mut ear), [vec![0xb0, 7, 64], vec![0xb0, 7, 65]]);
        assert!(heard(&mut ear).is_empty());
    }

    /// An encoding this build does not read is passed over rather than guessed
    /// at. A UMP packet's first bytes are not a status byte, and a mapping
    /// matching on one would answer to something nobody sent.
    #[test]
    fn an_encoding_this_build_cannot_read_says_nothing() {
        const UMP: u32 = 4;

        let mut ear = ear();
        ear.begin();

        ear.hear(Event {
            offset: 0,
            kind: UMP,
            data: &[0x20, 0xb0, 7, 64],
        });

        ear.hear(Event {
            offset: 1,
            kind: MIDI_1_0,
            data: &[0xb0, 7, 64],
        });

        assert_eq!(heard(&mut ear), [vec![0xb0, 7, 64]]);
    }

    /// A cycle nobody drained does not pile up. A control message says where a
    /// knob was, and the next one says where it is now.
    #[test]
    fn a_cycle_nobody_read_is_not_carried_into_the_next() {
        let mut ear = ear();

        ear.begin();
        ear.hear(Event {
            offset: 0,
            kind: MIDI_1_0,
            data: &[0xb0, 7, 1],
        });

        ear.begin();
        ear.hear(Event {
            offset: 0,
            kind: MIDI_1_0,
            data: &[0xb0, 7, 2],
        });

        assert_eq!(heard(&mut ear), [vec![0xb0, 7, 2]]);
    }
}
