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

use crate::mixer::{Acquire, Acquired, Clock, Deliveries, Delivery, Events, PortIndex, Transport};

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
}

/// Somewhere one finished output channel is going: a buffer on the livemix
/// node, still owned by the transport.
///
/// One variant, where there were two: a port standing as a device of its own is
/// written through its ordinary port now, and its node takes it from there.
pub(super) enum Taken<'a> {
    Node(PortOutputBuffer<'a>),
}

impl<'a, 'arena> PipeWire<'a, 'arena> {
    pub(super) fn new(
        node: &'a ClientNode,
        stats: &'a mut Stats,
        alloc: &'arena bumpalo::Bump,
    ) -> Self {
        Self {
            node,
            stats,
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

    fn acquire(&mut self, port: PortIndex, cycle: u32) -> Result<(Acquired, usize), Acquire> {
        let local = PortId::new(port.index() as u32);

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
        self.acquired.push(Some(Taken::Node(ob)));
        Ok((handle, capacity))
    }

    fn publish(&mut self, acquired: Acquired, samples: &[f32]) -> u32 {
        let Some(slot) = self.acquired.get_mut(acquired.index()) else {
            return 0;
        };

        let ob = match slot.take() {
            Some(Taken::Node(ob)) => ob,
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

        ob.have_data().stalled
    }

    fn publish_events(&mut self, _: Acquired, _: &Events) -> (usize, u32) {
        // **Nothing taken, which is the answer that loses nothing**: zero means
        // the mixer carries the whole run into the next cycle rather than
        // believing it went out. See `Events::commit`.
        //
        // The sequence codec is its own item — a `SPA_TYPE_Sequence` is a
        // different shape from the `&[f32]` region `publish` above copies into,
        // it has to be built through the pod crate's `Builder` rather than
        // written at a mapped region directly, and none of it can be honestly
        // checked without a graph on the other end. Unreachable until then:
        // nothing creates a MIDI port from the surface yet.
        (0, 0)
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
    pub(super) error: Option<anyhow::Error>,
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
    }
}

impl Deliveries for PipeWireDeliveries<'_> {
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
