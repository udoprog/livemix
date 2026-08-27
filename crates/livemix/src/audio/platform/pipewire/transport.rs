//! The mixer's [`Transport`], as one cycle of a PipeWire client node.
//!
//! Nothing here decides anything. The mixer asks for the clock, for what each
//! input port was handed, and for somewhere to put each finished output channel;
//! all three answers are already sitting in the node's buffers, and this is the
//! translation between what PipeWire left there and what the mixer expects to
//! find.

use std::mem::{self, MaybeUninit};
use std::ptr;

use anyhow::{Result, anyhow};
use client::memory::Region;
use client::{ClientNode, Direction, Mixes, PortId, PortInputBuffer, PortOutputBuffer, Stats};
use protocol::ffi;
use protocol::flags::ChunkFlags;

use crate::mixer::{
    Acquire, Acquired, Clock, Deliveries, Delivery, Event, EventSource, Events, PortIndex,
    Transport,
};

/// [`Transport`] over a PipeWire client node, for the span of one cycle.
///
/// Built fresh each cycle in the arena the mixer is already using, so it costs
/// nothing beyond the borrows it holds.
pub(super) struct PipeWire<'a, 'arena> {
    pub(super) node: &'a ClientNode,
    pub(super) stats: &'a mut Stats,
    /// Buffers taken this cycle, indexed by [`Acquired`].
    ///
    /// Held here rather than by the mixer so `PortOutputBuffer`'s own recycling
    /// keeps working untouched: `bumpalo::collections::Vec` runs its elements'
    /// destructors, so one that is never published still returns its
    /// reservation through `Drop` exactly as before. (`Bump::alloc` would
    /// *not*, that distinction is load-bearing here.)
    pub(super) acquired: bumpalo::collections::Vec<'arena, Option<Taken<'a>>>,
    /// Where a published sequence is assembled before being copied into an
    /// output buffer.
    ///
    /// On the bridge rather than here, because this struct is rebuilt in the
    /// arena every cycle and the scratch must not be: it is a few kilobytes, and
    /// standing one up per cycle is exactly the work the arena exists to avoid.
    pub(super) sequence_scratch: &'a mut SequenceScratch,
    /// Where an input port's sequence is read into, likewise reused; see
    /// [`SequenceEvents`].
    pub(super) sequence_events: &'a mut SequenceEvents,
    /// The streams a link is feeding into this desk's ports.
    ///
    /// On the bridge for the reason the scratch above is, and filled by the
    /// control plane: what is wired to what is a question about stored rules and
    /// live links, and neither is a thing a cycle may go and ask. What is left
    /// here is a port and a lock-free ring, which is all the cycle needs.
    pub(super) feeds: &'a mut [(PortIndex, crate::network::Feed)],
    /// The streams this desk's ports are feeding out to a link.
    ///
    /// The mirror of `feeds`, held and filled the same way: what is left here is
    /// a port and a lock-free ring, and which link it belongs to was settled on
    /// the control plane.
    pub(super) taps: &'a mut [(PortIndex, crate::network::Tap)],
}

/// The buffer a published sequence is assembled in.
///
/// Sized to what a MIDI port advertises room for, since that is the largest
/// buffer any peer will have negotiated against it: a sequence that overran this
/// could not have been published anyway.
pub(super) type SequenceScratch = pod::ArrayBuf<{ super::format::CONTROL_BUFFER_BYTES as usize }>;

/// Somewhere one finished output channel is going: a buffer on the livemix
/// node, still owned by the transport.
///
/// One variant, where there were two: a port standing as a device of its own is
/// written through its ordinary port now, and its node takes it from there.
pub(super) enum Taken<'a> {
    /// The buffer, and which port it was taken for.
    ///
    /// The port is carried because publishing does not otherwise say: what
    /// `publish_events` is handed is a handle to what was acquired, and the tap
    /// a link reads through is keyed by the port. See `Tap`.
    Node(PortOutputBuffer<'a>, PortIndex),
}

impl<'a, 'arena> PipeWire<'a, 'arena> {
    pub(super) fn new(
        node: &'a ClientNode,
        stats: &'a mut Stats,
        sequence_scratch: &'a mut SequenceScratch,
        sequence_events: &'a mut SequenceEvents,
        feeds: &'a mut [(PortIndex, crate::network::Feed)],
        taps: &'a mut [(PortIndex, crate::network::Tap)],
        alloc: &'arena bumpalo::Bump,
    ) -> Self {
        Self {
            node,
            stats,
            sequence_scratch,
            sequence_events,
            feeds,
            taps,
            acquired: bumpalo::collections::Vec::new_in(alloc),
        }
    }
}

impl Transport for PipeWire<'_, '_> {
    fn clock(&self) -> Option<Clock> {
        let clock = self.node.clock()?;

        Some(Clock {
            // In PipeWire the clock rate is a fraction of seconds per sample,
            // so its denominator is the rate in Hz.
            rate: clock.rate.denom,
            duration: clock.duration as usize,
            cycle: clock.cycle,
            nanos: clock.nanos(),
        })
    }

    fn start_cycle(&mut self) -> Result<bool> {
        let started = self.node.start_process(self.stats)?;

        #[cfg(feature = "timings")]
        if started
            && let Some(a) = &self.node.activation
            && let Some(at) = self.node.processing_started().map(|t| t.get())
        {
            let signal_time = unsafe { client::ptr::volatile!(a, signal_time).read() };
            let diff = at.wrapping_sub(signal_time);
            tracing::info!(target: "timings", ?diff, ?signal_time, started = ?at);
        }

        Ok(started)
    }

    fn end_cycle(&mut self) -> Result<Option<u64>> {
        self.node.end_process(self.stats)
    }

    fn inputs(
        &mut self,
        cycle: u32,
        visit: &mut dyn FnMut(PortIndex, &mut dyn Deliveries),
    ) -> Result<()> {
        for port in self.node.ports.input_ports() {
            let mut deliveries = PipeWireDeliveries {
                mixes: port.mixes(),
                cycle,
                current: None,
                current_events: None,
                events: false,
                sequence: &mut *self.sequence_events,
                error: None,
            };

            visit(PortIndex::new(port.id.index() as u32), &mut deliveries);

            // Release whatever the visitor was last handed, plus anything it
            // did not bother to walk to.
            deliveries.release();

            if let Some(e) = deliveries.error {
                return Err(e);
            }
        }

        // And the streams a link is feeding in, which are ports of this desk
        // like any other: a remote source is a `Delivery` and nothing below this
        // knows where it came from. See `network::Feed`.
        //
        // A quiet link costs the emptiness check and nothing else — which is
        // most wakeups, since the ordinary state of a MIDI port is that nobody
        // has pressed anything.
        for (port, feed) in self.feeds.iter_mut() {
            if feed.is_empty() {
                continue;
            }

            let mut deliveries = RemoteDeliveries { feed: Some(feed) };
            visit(*port, &mut deliveries);
        }

        // A port standing as a device of its own needs nothing here. Its node
        // is linked to this one like any other peer, so whatever it handed over
        // arrived through the port above with everything else.
        Ok(())
    }

    fn output_ports(&self, visit: &mut dyn FnMut(PortIndex)) {
        for port in self.node.ports.output_ports() {
            visit(PortIndex::new(port.id.index() as u32));
        }
    }

    fn has_peers(&self, port: PortIndex) -> bool {
        let Ok(port) = self
            .node
            .ports
            .get(Direction::Output, PortId::new(port.index() as u32))
        else {
            return false;
        };

        port.mixes().next().is_some()
    }

    fn acquire(&mut self, index: PortIndex, cycle: u32) -> Result<(Acquired, usize), Acquire> {
        let local = PortId::new(index.index() as u32);

        let Ok(port) = self.node.ports.get(Direction::Output, local) else {
            return Err(Acquire::Unnegotiated);
        };

        let ob = match port.next_output(cycle) {
            Ok(ob) => ob,
            Err(e) if e.no_free_buffer() => return Err(Acquire::Busy),
            Err(_) => return Err(Acquire::Unnegotiated),
        };

        // **The first block, asked for rather than indexed.** livemix advertises
        // one block per buffer, but how many a buffer actually has is read off
        // the wire in `use_buffers` and is the daemon's to decide — so a peer
        // announcing none is a `[0]` that panics the audio thread. A port with
        // no block is one that has not finished negotiating, which is a state
        // this already has an answer for.
        //
        // The region is a capacity rather than a length, so it may well be
        // larger than the quantum; the mixer decides what a short one means.
        let Some(data) = ob.buffer().datas.first() else {
            return Err(Acquire::Unnegotiated);
        };

        let Ok(region) = data.uninit_region().cast_array::<MaybeUninit<f32>>() else {
            return Err(Acquire::Unnegotiated);
        };

        let capacity = region.len();
        let handle = Acquired::new(self.acquired.len() as u32);
        self.acquired.push(Some(Taken::Node(ob, index)));
        Ok((handle, capacity))
    }

    fn publish(&mut self, acquired: Acquired, samples: &[f32]) -> u32 {
        let Some(slot) = self.acquired.get_mut(acquired.index()) else {
            return 0;
        };

        let (ob, port) = match slot.take() {
            Some(Taken::Node(ob, port)) => (ob, port),
            None => return 0,
        };

        // Asked for rather than indexed; see `acquire`. Nothing written is
        // nothing published, which is what a zero already means here.
        let Some(data) = ob.buffer().datas.first() else {
            return 0;
        };

        let Ok(region) = data.uninit_region().cast_array::<MaybeUninit<f32>>() else {
            return 0;
        };

        let len = region.len().min(samples.len());

        // SAFETY: The region is at least `len` samples long, and it is distinct
        // memory from the mixer's accumulator being copied out of.
        unsafe {
            ptr::copy_nonoverlapping(samples.as_ptr(), region.as_mut_ptr().cast::<f32>(), len);
        }

        data.write_chunk(ffi::Chunk {
            size: u32::try_from(len.saturating_mul(mem::size_of::<f32>())).unwrap_or(u32::MAX),
            offset: 0,
            stride: mem::size_of::<f32>() as i32,
            flags: ChunkFlags::NONE,
        });

        // **And out to whatever link this port feeds**, which is what went into
        // the buffer and not what the mixer offered: the two differ when the
        // buffer is shorter than the block, and a link fed the longer of them
        // would be carrying audio this desk did not play. The sequence path
        // above says the same thing about messages.
        for (tapped, tap) in self.taps.iter_mut() {
            if *tapped == port && tap.is_audio() {
                tap.send_block(&samples[..len]);
            }
        }

        ob.have_data().stalled
    }

    fn publish_events(&mut self, acquired: Acquired, events: &Events) -> (usize, u32) {
        let Some(slot) = self.acquired.get_mut(acquired.index()) else {
            return (0, 0);
        };

        let (ob, port) = match slot.take() {
            Some(Taken::Node(ob, port)) => (ob, port),
            None => return (0, 0),
        };

        // Asked for rather than indexed; see `acquire`.
        let Some(data) = ob.buffer().datas.first() else {
            return (0, 0);
        };

        let Ok(region) = data.uninit_region().cast_array::<MaybeUninit<u8>>() else {
            return (0, 0);
        };

        // **Built beside the buffer and then copied in.** The pod crate writes
        // through a `Writer`, and its two are a fixed inline array and one that
        // allocates — neither of which is a mapped region whose size is only
        // known at runtime. So the sequence is assembled in the scratch this
        // transport carries and copied across, which costs one pass over a few
        // kilobytes and keeps the audio thread out of the allocator.
        let scratch = &mut *self.sequence_scratch;
        scratch.clear();

        let mut published = 0usize;

        {
            let mut builder = pod::Builder::new(&mut *scratch);

            // A message that does not fit ends the run rather than being skipped
            // over: what follows it is *later*, and publishing a later message
            // while holding an earlier one back would reorder the stream.
            // `Events::commit` carries exactly the tail this stops at.
            let result = builder.as_mut().write_sequence(|seq| {
                for event in events.iter() {
                    if seq
                        .control()
                        .offset(event.offset)
                        .ty(event.kind)
                        .write(event.data)
                        .is_err()
                    {
                        break;
                    }

                    published += 1;
                }

                Ok(())
            });

            if result.is_err() {
                // Not even an empty sequence fit. Nothing published, everything
                // carried, which is what a zero says.
                return (0, 0);
            }
        }

        let bytes = scratch.as_bytes();

        if bytes.len() > region.len() {
            // The peer negotiated a buffer smaller than what livemix advertised
            // room for. A prefix would be half a message, so nothing goes and
            // the mixer keeps it all rather than corrupting the stream.
            return (0, 0);
        }

        // SAFETY: The region is at least `bytes.len()` long, and it is the
        // buffer's own memory rather than the scratch being copied out of.
        unsafe {
            ptr::copy_nonoverlapping(
                bytes.as_ptr(),
                region.as_mut_ptr().cast::<u8>(),
                bytes.len(),
            );
        }

        data.write_chunk(ffi::Chunk {
            size: u32::try_from(bytes.len()).unwrap_or(u32::MAX),
            offset: 0,
            // One byte, matching what the port advertised: a sequence is a run
            // of bytes rather than an array of fixed-width frames. See
            // `format::add_port_params`.
            stride: 1,
            flags: ChunkFlags::NONE,
        });

        // **And out to whatever link this port feeds**, which is exactly what
        // went into the buffer and no more: a message the port could not fit is
        // carried to the next cycle and published then, so a tap that took the
        // whole of what the mixer offered would send it twice.
        //
        // After the two ways out above, for the same reason: nothing published
        // is nothing sent.
        for (tapped, tap) in self.taps.iter_mut() {
            if *tapped != port {
                continue;
            }

            for event in events.iter().take(published) {
                tap.send(event.data);
            }
        }

        (published, ob.have_data().stalled)
    }
}

/// The sources feeding one PipeWire input port.
///
/// A buffer stays outstanding until the reader has moved on to the next one, so
/// the block the mixer is summing is never marked for refill underneath it.
pub(super) struct PipeWireDeliveries<'a> {
    pub(super) mixes: Mixes<'a>,
    pub(super) cycle: u32,
    /// The buffer currently lent to the reader, and the region descriptor the
    /// lent slice points through.
    ///
    /// The descriptor has to be held rather than dropped after taking a slice
    /// from it: it owns nothing and frees nothing, but the slice borrows *it*
    /// rather than the mapping, so it has to outlive what the reader is given.
    pub(super) current: Option<(PortInputBuffer<'a>, Region<[f32]>)>,
    /// The same, for a port carrying a sequence: its bytes are read as a pod
    /// rather than cast to samples, so the region is described differently.
    pub(super) current_events: Option<(PortInputBuffer<'a>, Region<[u8]>)>,
    /// Whether this port carries a sequence, as the mixer told it; see
    /// [`Deliveries::carries_events`].
    pub(super) events: bool,
    /// The source currently being handed over, where it is a run of messages.
    ///
    /// Borrowed from the bridge rather than owned, so its buffers are
    /// provisioned once and reused; this struct is rebuilt per port per cycle.
    pub(super) sequence: &'a mut SequenceEvents,
    pub(super) error: Option<anyhow::Error>,
}

/// One source's messages, taken out of the `SPA_TYPE_Sequence` its producer
/// left in the buffer.
///
/// **It owns them rather than borrowing them**, and that is the whole of why it
/// exists. Walking a sequence means holding a position inside the buffer being
/// walked, so anything that walked lazily would have to keep that walker beside
/// the mapped region it borrows — two fields of one struct, one pointing into
/// the other, which is the shape Rust has no cheap answer for. The sequence is
/// therefore read once, into here, and handed over from here.
///
/// The copy is the same one the write side makes, for the same reason and at the
/// same size. Nothing allocates: this is provisioned on the control plane and
/// reused, exactly as every other buffer on this path is.
#[derive(Default)]
pub(super) struct SequenceEvents {
    events: Events,
}

impl SequenceEvents {
    /// Read a producer's buffer into this, replacing whatever was in it.
    ///
    /// A buffer holding no sequence is a producer that wrote nothing this cycle,
    /// which is the ordinary state of a MIDI port rather than a fault.
    fn fill(&mut self, bytes: &[u8]) {
        self.events.begin();

        let pod = pod::Pod::new(pod::buf::slice(bytes));

        let Ok(mut sequence) = pod.as_ref().read_sequence() else {
            return;
        };

        while !sequence.is_empty() {
            // **A malformed sequence ends the run rather than the cycle.** It is
            // a peer writing nonsense into a buffer, and there is nothing livemix
            // can do about that and everything it can do about the other forty
            // channels — where the audio path's `error` funnel would take the
            // audio thread down for the life of the process.
            let Ok(control) = sequence.control() else {
                return;
            };

            let (offset, kind) = (control.offset(), control.ty());

            // Every control livemix carries is `spa_pod_bytes`, whatever kind of
            // message it holds: raw MIDI, UMP and OSC are all bytes, and so is
            // anything added later. One that is not is stepped over rather than
            // passed on — a `Properties` control is an object rather than a
            // message, and handing its bytes on as one would be nonsense on the
            // wire.
            let Ok(data) = control.value().read_unsized::<[u8]>() else {
                continue;
            };

            self.events.push(Event { offset, kind, data });
        }
    }
}

impl EventSource for SequenceEvents {
    fn drain(&mut self, sink: &mut dyn FnMut(Event<'_>)) {
        for event in self.events.iter() {
            sink(event);
        }

        // Offered once, exactly as a block is: a second call to the same source
        // hands nothing over.
        self.events.begin();
    }
}

impl PipeWireDeliveries<'_> {
    /// Hand back the buffer currently lent out, if any.
    pub(super) fn release(&mut self) {
        if let Some((ib, _)) = self.current.take() {
            // SAFETY: The reader is done with this block, it has either asked
            // for the next one or finished the port.
            unsafe {
                ib.need_data();
            }
        }

        // Whichever of the two this port lends; it is only ever one of them.
        if let Some((ib, _)) = self.current_events.take() {
            // SAFETY: As above; the reader has finished with this sequence.
            unsafe {
                ib.need_data();
            }
        }
    }
}

impl Deliveries for PipeWireDeliveries<'_> {
    fn carries_events(&mut self, events: bool) {
        self.events = events;
    }

    fn next(&mut self) -> Option<Delivery<'_>> {
        self.release();

        if self.error.is_some() {
            return None;
        }

        let mix = self.mixes.next()?;

        // A mix whose buffers have not arrived yet has nothing behind it, and
        // asking it for a block is the one call that answers `NoBufferForMix` --
        // an error, which on this path ends the audio thread for the life of the
        // process over a link that had simply not finished being set up.
        if !mix.is_negotiated() {
            return Some(Delivery::Inactive);
        }

        // A source that has not handed over its buffer by the time this
        // cycle runs cannot be waited for: the block is due now. Whether that is
        // a fault depends on whether it has ever delivered one -- see
        // `PortMixInner::delivered`.
        if !mix.have_data(self.cycle) {
            return Some(if mix.has_delivered() {
                Delivery::Missed
            } else {
                Delivery::Inactive
            });
        }

        let ib = match mix.next_input(self.cycle) {
            Ok(ib) => ib,
            Err(e) => {
                self.error = Some(e.into());
                return None;
            }
        };

        // Asked for rather than indexed; see `PipeWire::acquire`. A buffer with
        // no block is a peer that announced none, which is the error funnel this
        // path already has rather than a panicked audio thread.
        let Some(data) = ib.buffer().datas.first() else {
            self.error = Some(anyhow!("An input buffer with no data block"));
            return None;
        };

        // SAFETY: This is an input buffer the producer has handed over, so
        // its region is initialized.
        let Some(region) = (unsafe { data.valid_region() }) else {
            self.error = Some(anyhow!("No valid memory region"));
            return None;
        };

        if self.events {
            let region = match region.cast_array::<u8>() {
                Ok(region) => region,
                Err(e) => {
                    self.error = Some(e);
                    return None;
                }
            };

            // Held for the reason the audio region is: the slice below borrows
            // the descriptor rather than the mapping.
            let (_, region) = self.current_events.insert((ib, region));

            self.sequence.fill(region.as_slice());
            return Some(Delivery::Events(&mut *self.sequence));
        }

        let region = match region.cast_array::<f32>() {
            Ok(region) => region,
            Err(e) => {
                self.error = Some(e);
                return None;
            }
        };

        // Stored before the slice is taken, so what the reader gets borrows
        // from `self` and lives until the next call to `release`. An empty chunk
        // is handed on as the block it is rather than filtered here: what a
        // block of no samples *means* is the mixer's rule, and it has to be the
        // same one whichever transport delivered it.
        let (_, region) = self.current.insert((ib, region));
        Some(Delivery::Block(region.as_slice()))
    }
}

/// The one source a remotely-fed port has this cycle.
///
/// One, because a stream is a stream: two links feeding one port would be two
/// entries in the list above, visited one after the other, and the mixer merges
/// them exactly as it merges two capture devices patched to one strip.
struct RemoteDeliveries<'a> {
    feed: Option<&'a mut crate::network::Feed>,
}

impl Deliveries for RemoteDeliveries<'_> {
    /// Nothing to be told: a peer's feed is a *stream* of one kind, decided
    /// when the link was made, and this hands over whichever it holds. The
    /// mixer's answer would be the same one, arrived at a moment later.
    fn carries_events(&mut self, _: bool) {}

    fn next(&mut self) -> Option<Delivery<'_>> {
        let feed = self.feed.take()?;

        // **What it carries was settled when it was offered**, so this is a read
        // rather than a decision: a stream of samples is a block like any other
        // source hands over, and a stream of events is a sequence. Nothing below
        // this can tell either of them from one that came off a cable.
        if !feed.is_audio() {
            return Some(Delivery::Events(feed));
        }

        // **A stream that is starting and one that is failing are told apart**,
        // and the two variants below are what they are for: a link that has not
        // delivered its first block has dropped nothing, and counting that as an
        // xrun would paint a fault across the desk's health window every time a
        // peer is wired. One that *has* delivered and now has nothing is an
        // underrun, which is what drift looks like from this end — see
        // `network::feed`.
        let started = feed.started();

        match feed.block() {
            Some(block) => Some(Delivery::Block(block)),
            None if started => Some(Delivery::Missed),
            None => Some(Delivery::Inactive),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{SequenceEvents, SequenceScratch};
    use crate::mixer::{Event, EventSource, Events};

    /// `SPA_CONTROL_Midi`, which is what a raw MIDI 1.0 message rides as.
    const MIDI: u32 = 2;

    /// Write a run of messages the way `publish_events` does, and read it back
    /// the way an input port does.
    fn round_trip(events: &Events) -> Vec<(u32, u32, Vec<u8>)> {
        let mut scratch = SequenceScratch::new();

        {
            let mut builder = pod::Builder::new(&mut scratch);

            builder
                .as_mut()
                .write_sequence(|seq| {
                    for event in events.iter() {
                        seq.control()
                            .offset(event.offset)
                            .ty(event.kind)
                            .write(event.data)?;
                    }

                    Ok(())
                })
                .unwrap();
        }

        let mut read = SequenceEvents::default();
        read.fill(scratch.as_bytes());

        let mut out = Vec::new();
        read.drain(&mut |e| out.push((e.offset, e.kind, e.data.to_vec())));
        out
    }

    /// **What livemix writes is what livemix reads.**
    ///
    /// The two halves of the codec are the one place a mistake is invisible
    /// until a device is plugged in: a sequence written wrongly and read back by
    /// the same wrong reader agrees with itself, so this pins the *shape* — an
    /// offset, a control type and a run of bytes, all three surviving — rather
    /// than only that the pair is self-consistent.
    #[test]
    fn a_sequence_survives_being_written_and_read_back() {
        let mut events = Events::default();

        events.push(Event {
            offset: 0,
            kind: MIDI,
            data: &[0x90, 60, 100],
        });
        events.push(Event {
            offset: 32,
            kind: MIDI,
            data: &[0xb0, 7, 64],
        });
        // A kind livemix does not read, carried through untouched.
        events.push(Event {
            offset: 48,
            kind: 4,
            data: &[0x20, 0x90, 0x3c, 0x64],
        });

        assert_eq!(
            round_trip(&events),
            [
                (0, MIDI, vec![0x90, 60, 100]),
                (32, MIDI, vec![0xb0, 7, 64]),
                (48, 4, vec![0x20, 0x90, 0x3c, 0x64]),
            ]
        );
    }

    /// A message of an odd length survives whole.
    ///
    /// A pod pads every item to a four-byte boundary, so a three-byte note-on
    /// and a one-byte clock both sit in a four-byte hole — and a reader that
    /// took the *padded* size would hand on a message with a byte of nothing
    /// stuck to the end of it, which a synth reads as the start of another.
    #[test]
    fn an_odd_length_message_is_not_padded_on_the_way_back() {
        let mut events = Events::default();

        // One byte: a MIDI clock tick.
        events.push(Event {
            offset: 0,
            kind: MIDI,
            data: &[0xf8],
        });
        // Two: a program change.
        events.push(Event {
            offset: 1,
            kind: MIDI,
            data: &[0xc0, 5],
        });
        // Five, which is past the word and into the next hole.
        events.push(Event {
            offset: 2,
            kind: MIDI,
            data: &[0xf0, 0x7e, 0x00, 0x06, 0xf7],
        });

        let out = round_trip(&events);
        let lengths = out.iter().map(|(_, _, d)| d.len()).collect::<Vec<_>>();

        assert_eq!(lengths, [1, 2, 5], "a message came back padded");
        assert_eq!(out[2].2, vec![0xf0, 0x7e, 0x00, 0x06, 0xf7]);
    }

    /// A buffer holding no sequence at all reads as no messages, which is the
    /// ordinary state of a MIDI port rather than a fault.
    #[test]
    fn a_buffer_with_no_sequence_in_it_reads_as_nothing() {
        let mut read = SequenceEvents::default();

        for bytes in [&[][..], &[0u8; 3][..], &[0xff; 64][..]] {
            read.fill(bytes);

            let mut out = Vec::new();
            read.drain(&mut |e| out.push(e.offset));
            assert!(out.is_empty(), "{bytes:?} was read as messages");
        }
    }
}
