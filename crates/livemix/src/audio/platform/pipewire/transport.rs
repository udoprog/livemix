//! The mixer's [`Transport`], as one cycle of livemix's PipeWire nodes.
//!
//! The mix runs once every input-side node of the cycle has run (see
//! `schedule`), and reads and writes their ports here: an input strip channel
//! is the sum of every port carrying it, and an output's block goes to every
//! port carrying it. See `endpoints`.

use std::mem::{self, MaybeUninit};
use std::ptr;
use std::time::Instant;

use anyhow::{Result, anyhow};
use client::memory::Region;
use client::{ClientNode, Direction, Mixes, PortInputBuffer, PortOutputBuffer, Stream};
use protocol::ffi;
use protocol::flags::ChunkFlags;

use crate::mixer::{
    Acquire, Acquired, Clock, Deliveries, Delivery, Event, EventSource, Events, Injection,
    PortIndex, Published, Transport,
};

use super::endpoints::{Endpoint, Endpoints};

/// [`Transport`] over livemix's PipeWire nodes, for the span of one cycle.
pub(super) struct PipeWire<'a, 'arena> {
    pub(super) stream: &'a Stream,
    /// The node whose clock is the cycle's.
    pub(super) anchor: &'a ClientNode,
    pub(super) endpoints: &'a Endpoints,
    pub(super) acquired: bumpalo::collections::Vec<'arena, Option<Taken<'a, 'arena>>>,
    pub(super) sequence_scratch: &'a mut SequenceScratch,
    pub(super) sequence_events: &'a mut SequenceEvents,
    pub(super) feeds: &'a mut [(PortIndex, crate::network::Feed)],
    pub(super) taps: &'a mut [(PortIndex, crate::network::Tap)],
    pub(super) inject: &'a mut Option<Injection>,
    retiring: &'a [super::retirement::Retirement],
    alloc: &'arena bumpalo::Bump,
    started: Option<Instant>,
}

/// The buffer a published sequence is assembled in.
pub(super) type SequenceScratch = pod::ArrayBuf<{ super::format::CONTROL_BUFFER_BYTES as usize }>;

/// Somewhere one finished output channel is going: a buffer on every port
/// carrying it, still owned by the transport.
pub(super) struct Taken<'a, 'arena> {
    buffers: bumpalo::collections::Vec<'arena, PortOutputBuffer<'a>>,
    port: PortIndex,
}

impl<'a, 'arena> PipeWire<'a, 'arena> {
    #[allow(clippy::too_many_arguments)] // each argument is a distinct borrow the backend holds
    pub(super) fn new(
        stream: &'a Stream,
        anchor: &'a ClientNode,
        endpoints: &'a Endpoints,
        sequence_scratch: &'a mut SequenceScratch,
        sequence_events: &'a mut SequenceEvents,
        feeds: &'a mut [(PortIndex, crate::network::Feed)],
        taps: &'a mut [(PortIndex, crate::network::Tap)],
        inject: &'a mut Option<Injection>,
        retiring: &'a [super::retirement::Retirement],
        alloc: &'arena bumpalo::Bump,
    ) -> Self {
        Self {
            stream,
            anchor,
            endpoints,
            sequence_scratch,
            sequence_events,
            feeds,
            taps,
            inject,
            retiring,
            alloc,
            started: None,
            acquired: bumpalo::collections::Vec::new_in(alloc),
        }
    }

    /// One of livemix's output ports, by where it is.
    fn output(&self, (node, port): Endpoint) -> Option<&'a client::Port> {
        self.stream
            .node(node)
            .ok()?
            .ports
            .get(Direction::Output, port)
            .ok()
    }
}

/// The samples of one output buffer, as a region to write into.
fn samples(ob: &PortOutputBuffer<'_>) -> Option<Region<[MaybeUninit<f32>]>> {
    ob.buffer()
        .datas
        .first()?
        .uninit_region()
        .cast_array::<MaybeUninit<f32>>()
        .ok()
}

impl Transport for PipeWire<'_, '_> {
    fn clock(&self) -> Option<Clock> {
        let clock = self.anchor.clock()?;

        Some(Clock {
            rate: clock.rate.denom,
            duration: clock.duration as usize,
            cycle: clock.cycle,
            nanos: clock.nanos(),
        })
    }

    /// Every input-side node has started and finished already by now; what is
    /// timed is the mix.
    fn start_cycle(&mut self) -> Result<bool> {
        self.started = Some(Instant::now());
        Ok(true)
    }

    fn end_cycle(&mut self) -> Result<Option<u64>> {
        let Some(started) = self.started.take() else {
            return Ok(None);
        };

        Ok(Some(
            u64::try_from(started.elapsed().as_nanos()).unwrap_or(u64::MAX),
        ))
    }

    fn inputs(
        &mut self,
        cycle: u32,
        visit: &mut dyn FnMut(PortIndex, &mut dyn Deliveries),
    ) -> Result<()> {
        for (index, ports) in &self.endpoints.inputs {
            let mut deliveries = PipeWireDeliveries {
                stream: self.stream,
                ports: ports.iter(),
                mixes: None,
                cycle,
                current: None,
                current_events: None,
                events: false,
                sequence: &mut *self.sequence_events,
                error: None,
            };

            visit(*index, &mut deliveries);

            deliveries.release();

            if let Some(e) = deliveries.error {
                return Err(e);
            }
        }

        for (port, feed) in self.feeds.iter_mut() {
            if feed.is_empty() {
                continue;
            }

            let mut deliveries = RemoteDeliveries { feed: Some(feed) };
            visit(*port, &mut deliveries);
        }

        if let Some(inject) = self.inject.as_mut() {
            inject.visit(visit);
        }

        Ok(())
    }

    fn output_ports(&self, visit: &mut dyn FnMut(PortIndex)) {
        for (index, _) in &self.endpoints.outputs {
            visit(*index);
        }
    }

    fn has_peers(&self, port: PortIndex) -> bool {
        self.endpoints
            .of(Direction::Output, port)
            .iter()
            .filter_map(|&at| self.output(at))
            .any(|port| port.mixes().next().is_some())
    }

    fn acquire(&mut self, index: PortIndex, cycle: u32) -> Result<(Acquired, usize), Acquire> {
        let retirement = self
            .retiring
            .iter()
            .find(|retirement| retirement.owns(index));

        let mut buffers = bumpalo::collections::Vec::new_in(self.alloc);
        let mut capacity = usize::MAX;
        let mut busy = false;

        for &at in self.endpoints.of(Direction::Output, index) {
            let Some(port) = self.output(at) else {
                continue;
            };

            if retirement.is_some_and(|retirement| !retirement.can_publish(at.0, port)) {
                return Err(Acquire::Busy);
            }

            let ob = match port.next_output(cycle) {
                Ok(ob) => ob,
                Err(e) if e.no_free_buffer() => {
                    busy = true;
                    continue;
                }
                Err(_) => continue,
            };

            let Some(region) = samples(&ob) else {
                continue;
            };

            capacity = capacity.min(region.len());
            buffers.push(ob);
        }

        if buffers.is_empty() {
            return Err(if busy {
                Acquire::Busy
            } else {
                Acquire::Unnegotiated
            });
        }

        let handle = Acquired::new(self.acquired.len() as u32);
        self.acquired.push(Some(Taken {
            buffers,
            port: index,
        }));
        Ok((handle, capacity))
    }

    fn publish(&mut self, acquired: Acquired, samples: &[f32]) -> u32 {
        let Some(Some(taken)) = self.acquired.get_mut(acquired.index()).map(Option::take) else {
            return 0;
        };

        let mut stalled = 0;
        let mut len = 0;

        for ob in taken.buffers {
            let Some(data) = ob.buffer().datas.first() else {
                continue;
            };

            let Ok(region) = data.uninit_region().cast_array::<MaybeUninit<f32>>() else {
                continue;
            };

            len = region.len().min(samples.len());

            unsafe {
                ptr::copy_nonoverlapping(samples.as_ptr(), region.as_mut_ptr().cast::<f32>(), len);
            }

            data.write_chunk(ffi::Chunk {
                size: u32::try_from(len.saturating_mul(mem::size_of::<f32>())).unwrap_or(u32::MAX),
                offset: 0,
                stride: mem::size_of::<f32>() as i32,
                flags: ChunkFlags::NONE,
            });

            stalled += ob.have_data().stalled;
        }

        for (tapped, tap) in self.taps.iter_mut() {
            if *tapped == taken.port && tap.is_audio() {
                tap.send_block(&samples[..len]);
            }
        }

        stalled
    }

    fn publish_events(&mut self, acquired: Acquired, events: &Events) -> Published {
        let Some(Some(taken)) = self.acquired.get_mut(acquired.index()).map(Option::take) else {
            return Published::default();
        };

        let port = taken.port;

        let room = taken
            .buffers
            .iter()
            .filter_map(|ob| {
                let data = ob.buffer().datas.first()?;
                let region = data.uninit_region().cast_array::<MaybeUninit<u8>>().ok()?;
                Some(region.len())
            })
            .min();

        let Some(room) = room else {
            return Published::default();
        };

        let scratch = &mut *self.sequence_scratch;
        scratch.clear();

        let mut published = 0usize;
        let mut unsendable = false;

        for limit in [usize::MAX, 1] {
            scratch.clear();
            published = 0;

            let mut builder = pod::Builder::new(&mut *scratch);

            let result = builder.as_mut().write_sequence(|seq| {
                for event in events.iter().take(limit) {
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
                return Published::default();
            }

            if scratch.as_bytes().len() <= room {
                break;
            }

            if limit == 1 {
                unsendable = published > 0;
                published = 0;
                break;
            }
        }

        if unsendable {
            return Published {
                sent: 0,
                stalled: 0,
                unsendable: true,
            };
        }

        if published == 0 {
            return Published::default();
        }

        let bytes = scratch.as_bytes();
        let mut stalled = 0;

        for ob in taken.buffers {
            let Some(data) = ob.buffer().datas.first() else {
                continue;
            };

            let Ok(region) = data.uninit_region().cast_array::<MaybeUninit<u8>>() else {
                continue;
            };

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
                stride: 1,
                flags: ChunkFlags::NONE,
            });

            stalled += ob.have_data().stalled;
        }

        for (tapped, tap) in self.taps.iter_mut() {
            if *tapped != port {
                continue;
            }

            // The port is going, and the tap goes with it: `to_port` no longer
            // resolves it, so the next `reconcile_feeds` leaves this pair out
            // of what it wants and `wire_taps` releases the sender. The skip
            // covers only the window in between.
            //
            // What is published here is the retirement's release batch, owed
            // to the PipeWire receivers still holding this port's buffers and
            // acknowledged through `Retirement`. A tap owes its releases to the
            // far end and owes them alone, and its debt goes with it, so the
            // batch is not the tap's to carry; the far end releases what it was
            // left holding once its source stops carrying, as it must anyway
            // for a peer that goes without warning.
            //
            // Not the reason, though it reads like one: nothing can reuse the
            // retiring slot meanwhile, `output_slots.release` running only in
            // `release_retired_output` at the end.
            if self.retiring.iter().any(|retirement| retirement.owns(port)) {
                continue;
            }

            for event in events.iter().take(published) {
                tap.forward(event);
            }
        }

        Published {
            sent: published,
            stalled,
            unsendable: false,
        }
    }

    fn release(&mut self, acquired: Acquired) {
        if let Some(slot) = self.acquired.get_mut(acquired.index()) {
            drop(slot.take());
        }
    }
}

/// The sources feeding one input strip channel: every peer of every port
/// carrying it.
pub(super) struct PipeWireDeliveries<'a> {
    stream: &'a Stream,
    ports: std::slice::Iter<'a, Endpoint>,
    mixes: Option<Mixes<'a>>,
    cycle: u32,
    current: Option<(PortInputBuffer<'a>, Region<[f32]>)>,
    current_events: Option<(PortInputBuffer<'a>, Region<[u8]>)>,
    events: bool,
    sequence: &'a mut SequenceEvents,
    error: Option<anyhow::Error>,
}

/// One source's messages, taken out of the `SPA_TYPE_Sequence` its producer
/// left in the buffer.
#[derive(Default)]
pub(super) struct SequenceEvents {
    events: Events,
}

impl SequenceEvents {
    /// Read a producer's buffer into this, replacing whatever was in it.
    fn fill(&mut self, bytes: &[u8]) {
        self.events.begin();

        let pod = pod::Pod::new(pod::buf::slice(bytes));

        let Ok(mut sequence) = pod.as_ref().read_sequence() else {
            return;
        };

        while !sequence.is_empty() {
            let Ok(control) = sequence.control() else {
                return;
            };

            let (offset, kind) = (control.offset(), control.ty());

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

        self.events.begin();
    }
}

impl PipeWireDeliveries<'_> {
    /// Hand back the buffer currently lent out, if any.
    fn release(&mut self) {
        if let Some((ib, _)) = self.current.take() {
            unsafe {
                ib.need_data();
            }
        }

        if let Some((ib, _)) = self.current_events.take() {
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

        let mix = loop {
            if let Some(mix) = self.mixes.as_mut().and_then(Iterator::next) {
                break mix;
            }

            let &(node, port) = self.ports.next()?;

            self.mixes = self
                .stream
                .node(node)
                .ok()
                .and_then(|node| node.ports.get(Direction::Input, port).ok())
                .map(client::Port::mixes);
        };

        if !mix.is_negotiated() {
            return Some(Delivery::Inactive);
        }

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
                tracing::debug!(mix = ?mix.id(), "No input buffer to take: {e}");

                return Some(if mix.has_delivered() {
                    Delivery::Missed
                } else {
                    Delivery::Inactive
                });
            }
        };

        let Some(data) = ib.buffer().datas.first() else {
            self.error = Some(anyhow!("An input buffer with no data block"));
            return None;
        };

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

            let (_, region) = self.current_events.insert((ib, region));

            // SAFETY: current_events retains the input buffer, keeping the published
            // bytes owned for reading while the sequence borrows them.
            self.sequence.fill(unsafe { region.as_slice() });
            return Some(Delivery::Events(&mut *self.sequence));
        }

        let region = match region.cast_array::<f32>() {
            Ok(region) => region,
            Err(e) => {
                self.error = Some(e);
                return None;
            }
        };

        let (_, region) = self.current.insert((ib, region));
        // SAFETY: current retains the input buffer for the returned borrow;
        // PipeWire cannot recycle its initialized samples until it is released.
        Some(Delivery::Block(unsafe { region.as_slice() }))
    }
}

/// The one source a remotely-fed port has this cycle.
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

        if !feed.is_audio() {
            return Some(Delivery::Events(feed));
        }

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
    use crate::mixer::InjectedDeliveries;
    use crate::mixer::{Deliveries, Delivery, Event, EventSource, Events};
    use crate::network::Messages;

    /// `SPA_CONTROL_Midi`, which is what a raw MIDI 1.0 message rides as.
    const MIDI: u32 = 2;

    /// **A strike queue is offered once and then done.** `read_inputs` pulls a
    /// port's deliveries until one answers `None`, so a source that answers
    /// `Some` for ever is a cycle that never ends: the first note played on the
    /// virtual instrument spins the audio thread rather than sounding, and
    /// every port behind it in that cycle goes unread.
    #[test]
    fn a_strike_queue_is_offered_once() {
        let (mut tx, mut rx) = Messages::with_bytes(1024);

        assert!(tx.send(&[0x90, 60, 96]));
        assert!(tx.send(&[0x80, 60, 0]));

        let mut deliveries = InjectedDeliveries::new(&mut rx);

        let mut heard = Vec::new();
        let mut offers = 0;

        while let Some(delivery) = deliveries.next() {
            offers += 1;

            assert!(offers <= 2, "the strike queue offered itself for ever");

            match delivery {
                Delivery::Events(source) => {
                    source.drain(&mut |event| heard.push(event.data.to_vec()));
                }
                _ => panic!("a strike queue delivers events"),
            }
        }

        assert_eq!(offers, 1);
        assert_eq!(heard, [vec![0x90, 60, 96], vec![0x80, 60, 0]]);
    }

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
    #[test]
    fn an_odd_length_message_is_not_padded_on_the_way_back() {
        let mut events = Events::default();

        events.push(Event {
            offset: 0,
            kind: MIDI,
            data: &[0xf8],
        });
        events.push(Event {
            offset: 1,
            kind: MIDI,
            data: &[0xc0, 5],
        });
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
