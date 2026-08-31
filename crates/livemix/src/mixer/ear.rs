//! What a control port heard this cycle, waiting for the pass that can act on it.

use std::time::Instant;

use api::PortId;

use super::{Event, Events};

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

/// One control port, and what it has said this cycle.
pub(crate) struct Ear {
    pub(crate) port: PortId,
    events: Events,
    heard_at: Option<Instant>,
}

impl Ear {
    pub(crate) fn new(port: PortId) -> Self {
        Self {
            port,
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
    pub(crate) fn drain(&mut self, sink: &mut dyn FnMut(PortId, &[u8])) {
        let port = self.port;

        if let Some(heard_at) = self.heard_at.take() {
            tracing::debug!(
                target: LATENCY_TARGET,
                port = ?port,
                waited_us = heard_at.elapsed().as_micros() as u64,
                "Heard in the cycle, acted on between cycles"
            );
        }

        for event in self.events.iter() {
            tracing::trace!(kind = event.kind, data = ?event.data, "heard");

            if event.kind != super::notes::MIDI_1_0 {
                continue;
            }

            sink(port, event.data);
        }

        self.events.begin();
    }

    /// Messages this ear could not hold, and has not reported yet.
    #[inline]
    pub(crate) fn take_dropped(&mut self) -> u32 {
        self.events.take_dropped()
    }
}

/// One raw MIDI 1.0 message queued for a feedback port.
pub(crate) fn told(data: &[u8]) -> Event<'_> {
    Event {
        offset: 0,
        kind: super::notes::MIDI_1_0,
        data,
    }
}

#[cfg(test)]
mod tests {
    use api::PortId;

    use super::{Ear, Event};
    use crate::mixer::notes::MIDI_1_0;

    fn ear() -> Ear {
        Ear::new(PortId::new(7))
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
