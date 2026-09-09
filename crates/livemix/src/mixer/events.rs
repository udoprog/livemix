//! MIDI as the mixer carries it: whole messages, placed in a cycle.

use super::Format;

/// The largest run of bytes one channel will hold for a cycle.
pub(crate) const EVENT_BYTES: usize = 16 * 1024;

/// How many messages one channel will hold for a cycle.
pub(crate) const EVENT_COUNT: usize = 1024;

/// One MIDI message, and where in the cycle it falls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Event<'a> {
    pub(crate) offset: u32,
    pub(crate) kind: u32,
    pub(crate) data: &'a [u8],
}

/// The messages one source handed an input channel this cycle.
pub(crate) trait EventSource {
    /// Hand every message over, one at a time.
    fn drain(&mut self, sink: &mut dyn FnMut(Event<'_>));
}

/// Where a route's messages go on the way out, and what a refusal means there.
/// A destination that is not an [`Events`] buffer - a peer's stream - owes its
/// releases on the same terms, so [`super::Notes`] is written against this
/// rather than against the buffer.
pub(crate) trait Accumulator {
    /// Take one message, or refuse it. A refusal is retryable.
    fn try_push(&mut self, event: Event<'_>) -> bool;

    /// Give up on `count` messages this refused, which are not retried.
    fn discard(&mut self, count: u32);
}

impl Accumulator for Events {
    #[inline]
    fn try_push(&mut self, event: Event<'_>) -> bool {
        Events::try_push(self, event)
    }

    #[inline]
    fn discard(&mut self, count: u32) {
        Events::discard(self, count);
    }
}

/// Where one message sits in an [`Events`] buffer.
#[derive(Debug, Clone, Copy)]
struct Span {
    offset: u32,
    kind: u32,
    start: u32,
    len: u32,
}

/// One channel's messages for a cycle: the merge accumulator on the way in, and
/// what is published on the way out.
pub(crate) struct Events {
    spans: Vec<Span>,
    bytes: Vec<u8>,
    carried: Vec<Span>,
    carried_bytes: Vec<u8>,
    scratch: Vec<Span>,
    scratch_bytes: Vec<u8>,
    dropped: u32,
}

impl Default for Events {
    fn default() -> Self {
        Self {
            spans: Vec::with_capacity(EVENT_COUNT),
            bytes: Vec::with_capacity(EVENT_BYTES),
            carried: Vec::with_capacity(EVENT_COUNT),
            carried_bytes: Vec::with_capacity(EVENT_BYTES),
            scratch: Vec::with_capacity(EVENT_COUNT),
            scratch_bytes: Vec::with_capacity(EVENT_BYTES),
            dropped: 0,
        }
    }
}

impl Events {
    /// Start a fresh cycle, keeping whatever is still waiting to be published.
    #[inline]
    pub(crate) fn begin(&mut self) {
        self.spans.clear();
        self.bytes.clear();
    }

    /// Take one message, keeping the buffer ordered by offset.
    pub(crate) fn push(&mut self, event: Event<'_>) -> bool {
        let accepted = self.try_push(event);
        if !accepted {
            self.discard(1);
        }
        accepted
    }

    pub(crate) fn discard(&mut self, count: u32) {
        self.dropped = self.dropped.saturating_add(count);
    }

    /// A retryable message is not dropped when admission fails. Count carried
    /// occupancy here: accepting more than commit can retain would lose a
    /// release after its owner had already marked it delivered.
    pub(crate) fn try_push(&mut self, event: Event<'_>) -> bool {
        if self.carried.len() + self.spans.len() >= EVENT_COUNT
            || self.carried_bytes.len() + self.bytes.len() + event.data.len() > EVENT_BYTES
        {
            return false;
        }

        let start = self.bytes.len() as u32;
        self.bytes.extend_from_slice(event.data);

        let span = Span {
            offset: event.offset,
            kind: event.kind,
            start,
            len: event.data.len() as u32,
        };

        let mut at = self.spans.len();

        while at > 0 && self.spans[at - 1].offset > span.offset {
            at -= 1;
        }

        self.spans.insert(at, span);
        true
    }

    /// Whether this channel has anything to publish.
    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.spans.is_empty() && self.carried.is_empty()
    }

    pub(crate) fn has_dropped(&self) -> bool {
        self.dropped != 0
    }

    /// How many messages this channel has given up on, since it was last asked.
    #[inline]
    pub(crate) fn take_dropped(&mut self) -> u32 {
        core::mem::take(&mut self.dropped)
    }

    /// **Give up on the message at the head**, which is what a channel must do
    /// with one no buffer of this port's will ever carry.
    pub(crate) fn drop_head(&mut self) {
        if self.is_empty() {
            return;
        }

        self.dropped = self.dropped.saturating_add(1);
        self.commit(1);
    }

    /// Every message this channel is holding, carried first and then this
    /// cycle's, in publication order.
    #[inline]
    pub(crate) fn iter(&self) -> impl Iterator<Item = Event<'_>> {
        let carried = self.carried.iter().map(|s| Event {
            offset: 0,
            kind: s.kind,
            data: &self.carried_bytes[s.start as usize..(s.start + s.len) as usize],
        });

        let fresh = self.spans.iter().map(|s| Event {
            offset: s.offset,
            kind: s.kind,
            data: &self.bytes[s.start as usize..(s.start + s.len) as usize],
        });

        carried.chain(fresh)
    }

    /// Record that the first `published` messages went out, and carry the rest.
    pub(crate) fn commit(&mut self, published: usize) {
        let from_carried = published.min(self.carried.len());
        let from_fresh = published - from_carried;

        self.scratch.clear();
        self.scratch_bytes.clear();

        for span in &self.carried[from_carried..] {
            let data = &self.carried_bytes[span.start as usize..(span.start + span.len) as usize];
            push_span(
                &mut self.scratch,
                &mut self.scratch_bytes,
                span.kind,
                data,
                &mut self.dropped,
            );
        }

        for span in self.spans.get(from_fresh..).unwrap_or_default() {
            let data = &self.bytes[span.start as usize..(span.start + span.len) as usize];
            push_span(
                &mut self.scratch,
                &mut self.scratch_bytes,
                span.kind,
                data,
                &mut self.dropped,
            );
        }

        core::mem::swap(&mut self.carried, &mut self.scratch);
        core::mem::swap(&mut self.carried_bytes, &mut self.scratch_bytes);

        self.spans.clear();
        self.bytes.clear();
    }
}

/// Append one already-placed message to a carried run, or count it lost.
#[inline]
fn push_span(
    spans: &mut Vec<Span>,
    bytes: &mut Vec<u8>,
    kind: u32,
    data: &[u8],
    dropped: &mut u32,
) {
    if spans.len() >= EVENT_COUNT || bytes.len() + data.len() > EVENT_BYTES {
        *dropped += 1;
        return;
    }

    let start = bytes.len() as u32;
    bytes.extend_from_slice(data);

    spans.push(Span {
        offset: 0,
        kind,
        start,
        len: data.len() as u32,
    });
}

/// Whether a channel's negotiated format makes it one of these.
#[inline]
pub(crate) fn carries_events(format: Option<Format>) -> bool {
    matches!(format, Some(Format::Midi))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Raw MIDI, which is `SPA_CONTROL_Midi`. The number is the transport's and
    /// nothing here reads it; see [`Event::kind`].
    const MIDI: u32 = 2;

    fn ev(offset: u32, data: &[u8]) -> Event<'_> {
        Event {
            offset,
            kind: MIDI,
            data,
        }
    }

    fn placed(events: &Events) -> Vec<(u32, Vec<u8>)> {
        events.iter().map(|e| (e.offset, e.data.to_vec())).collect()
    }

    /// **Merging is an interleave by offset, and never an addition.** Two
    /// sources routed to one destination are two streams of a shared timeline,
    /// so what leaves is both of them in the order they happened — which is the
    /// whole of what a MIDI bus does, and the reason it is not a summing bus
    /// with different arithmetic.
    #[test]
    fn two_sources_interleave_by_when_they_happened() {
        let mut events = Events::default();

        events.push(ev(0, &[0x90, 60, 100]));
        events.push(ev(64, &[0x80, 60, 0]));

        events.push(ev(32, &[0xb0, 7, 90]));

        assert_eq!(
            placed(&events),
            [
                (0, vec![0x90, 60, 100]),
                (32, vec![0xb0, 7, 90]),
                (64, vec![0x80, 60, 0]),
            ]
        );
    }

    /// **Two messages at one offset keep the order they arrived in.** A note-off
    /// and a note-on at the same instant are a different sound in each order:
    /// off-then-on is a restruck note, on-then-off is silence. There is no
    /// timestamp to tell them apart, so the only stable answer is the order the
    /// sources were walked in, and a sort that was not stable here would make
    /// the sound depend on how the buffer happened to be laid out.
    #[test]
    fn messages_at_one_offset_keep_their_arrival_order() {
        let mut events = Events::default();

        events.push(ev(16, &[0x80, 60, 0]));
        events.push(ev(16, &[0x90, 60, 100]));
        events.push(ev(16, &[0xb0, 64, 127]));
        events.push(ev(4, &[0xf8]));

        assert_eq!(
            placed(&events),
            [
                (4, vec![0xf8]),
                (16, vec![0x80, 60, 0]),
                (16, vec![0x90, 60, 100]),
                (16, vec![0xb0, 64, 127]),
            ]
        );
    }

    /// **What does not fit waits, whole, and goes out first next time.**
    #[test]
    fn what_does_not_fit_is_carried_and_leads_the_next_cycle() {
        let mut events = Events::default();

        events.push(ev(0, &[0x90, 60, 100]));
        events.push(ev(8, &[0x90, 62, 100]));
        events.push(ev(16, &[0x90, 64, 100]));

        events.commit(1);

        assert_eq!(
            placed(&events),
            [(0, vec![0x90, 62, 100]), (0, vec![0x90, 64, 100]),],
            "what did not fit is still waiting, in order and at offset zero"
        );

        events.begin();
        events.push(ev(32, &[0x80, 60, 0]));

        assert_eq!(
            placed(&events),
            [
                (0, vec![0x90, 62, 100]),
                (0, vec![0x90, 64, 100]),
                (32, vec![0x80, 60, 0]),
            ]
        );

        events.commit(3);
        assert!(events.is_empty());
        assert_eq!(events.take_dropped(), 0);
    }

    /// A message larger than any buffer could hold is dropped and counted, not
    /// sent in pieces.
    #[test]
    fn a_message_too_large_to_ever_send_is_dropped_and_counted() {
        let mut events = Events::default();

        let huge = vec![0u8; EVENT_BYTES + 1];
        events.push(ev(0, &huge));

        assert!(events.is_empty(), "nothing was taken");
        assert_eq!(events.take_dropped(), 1);
        assert_eq!(events.take_dropped(), 0, "counted once, and then reset");

        let dump = vec![0xf7u8; 4096];
        events.push(ev(0, &dump));

        assert_eq!(events.iter().count(), 1);
        assert_eq!(events.iter().next().unwrap().data.len(), 4096);
        assert_eq!(events.take_dropped(), 0);
    }

    /// A channel already holding as much as it is provisioned for drops what it
    /// cannot take rather than growing, because growing is an allocation and
    /// this runs inside a cycle.
    #[test]
    fn a_full_channel_drops_rather_than_allocating() {
        let mut events = Events::default();

        for i in 0..EVENT_COUNT + 8 {
            events.push(ev(i as u32, &[0xb0, 7, 64]));
        }

        assert_eq!(events.iter().count(), EVENT_COUNT);
        assert_eq!(events.take_dropped(), 8);
    }

    #[test]
    fn carried_messages_reserve_admission_capacity() {
        for byte_bound in [false, true] {
            let mut events = Events::default();
            if byte_bound {
                assert!(events.push(ev(0, &vec![0; EVENT_BYTES - 2])));
            } else {
                for _ in 0..EVENT_COUNT {
                    assert!(events.push(ev(0, &[0xf8])));
                }
            }
            events.commit(0);
            events.begin();
            assert!(!events.try_push(ev(0, &[0x80, 60, 0])));
            assert_eq!(events.take_dropped(), 0, "a retry is not a loss");
            assert!(!events.push(ev(0, &[0x90, 60, 1])));
            assert_eq!(events.take_dropped(), 1);
            let held = events.iter().count();
            events.commit(0);
            assert_eq!(events.iter().count(), held);
            assert_eq!(
                events.take_dropped(),
                0,
                "commit cannot reject accepted messages"
            );
            events.commit(held);
            assert!(events.try_push(ev(0, &[0x80, 60, 0])));
        }
    }

    /// **A message leaves as the kind it arrived as.** livemix routes MIDI
    /// rather than reading it, and the two encodings in the wild — raw bytes and
    /// UMP — are not interchangeable: handing a UMP packet to a peer expecting
    /// raw MIDI is nonsense, and converting is work a router has no reason to
    /// do. A kind this build has never heard of has to survive for the same
    /// reason, so it is carried rather than matched on.
    #[test]
    fn a_message_leaves_as_the_kind_it_arrived_as() {
        const UMP: u32 = 4;
        const UNHEARD_OF: u32 = 9999;

        let mut events = Events::default();

        events.push(Event {
            offset: 0,
            kind: UMP,
            data: &[0x20, 0x90, 0x3c, 0x64],
        });
        events.push(ev(8, &[0x90, 60, 100]));
        events.push(Event {
            offset: 16,
            kind: UNHEARD_OF,
            data: &[0x01],
        });

        let kinds = events.iter().map(|e| e.kind).collect::<Vec<_>>();
        assert_eq!(kinds, [UMP, MIDI, UNHEARD_OF]);

        events.commit(0);
        let kinds = events.iter().map(|e| e.kind).collect::<Vec<_>>();
        assert_eq!(kinds, [UMP, MIDI, UNHEARD_OF]);
    }

    /// Only a negotiated sequence carries events; a channel with no format at
    /// all carries neither and is skipped before this is asked.
    #[test]
    fn only_a_sequence_carries_events() {
        assert!(carries_events(Some(Format::Midi)));
        assert!(!carries_events(Some(Format::Audio { rate: 48_000 })));
        assert!(!carries_events(None));
    }
}
