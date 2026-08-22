use core::fmt;
use core::marker::PhantomData;
use core::mem::{self, ManuallyDrop};
use core::ptr::NonNull;

use core::str::FromStr;
use core::sync::atomic::{AtomicBool, Ordering};
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::slice;

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use anyhow::{Result, bail};
use bittle::Bits;
use bittle::BitsMut;
use pod::{
    AsSlice, ChoiceType, DynamicBuf, Object, PodItem, PodSink, PodStream, Readable, Type, Writable,
};
use protocol::Properties;
use protocol::consts;
use protocol::flags::{ParamFlags, Status};
use protocol::id;
use protocol::{ffi, flags, object};
use tracing::Level;

use crate::Parameters;
use crate::buffer::Buffer;
use crate::id::ParseIdError;
use crate::memory::Memory;
use crate::ptr::atomic;
use crate::{Buffers, Direction, Region};

/// An error indicating that a port associated with the specified id is missing.
///
/// See [`Ports::input_port()`] and [`Ports::output_port()`].
#[derive(Debug)]
pub struct MissingPort {
    id: PortId,
}

impl fmt::Display for MissingPort {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Port {} not found", self.id)
    }
}

impl core::error::Error for MissingPort {}

/// An error caused by calling [`PortBuffers::next_input`] when the port is in
/// an unexpected state.
pub struct NextBufferError {
    kind: NextBufferErrorKind,
}

impl NextBufferError {
    /// Test if the error is due to every buffer in the pool being in flight.
    ///
    /// This is distinct from [`NextBufferError::no_buffers`]: the pool exists
    /// but is exhausted, which means the port really did miss the cycle.
    #[inline]
    pub fn no_free_buffer(&self) -> bool {
        matches!(self.kind, NextBufferErrorKind::NoFreeBuffer)
    }

    /// Test if the error is due to the port having no buffers negotiated yet.
    ///
    /// A port that has not been through `use_buffers` cannot produce anything,
    /// but that is a setup state rather than a missed cycle.
    #[inline]
    pub fn no_buffers(&self) -> bool {
        matches!(self.kind, NextBufferErrorKind::NoBuffers)
    }
}

impl fmt::Display for NextBufferError {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.kind {
            NextBufferErrorKind::NoData => write!(f, "No data available in the port mix"),
            NextBufferErrorKind::NoBufferForMix { mix_id } => {
                write!(f, "No buffer found for mix {mix_id}")
            }
            NextBufferErrorKind::InvalidBufferId { mix_id, id, len } => {
                write!(
                    f,
                    "Invalid buffer ID {id} for mix {mix_id}, expected index in range [0, {len})"
                )
            }
            NextBufferErrorKind::OutputBufferMismatch { len } => {
                write!(
                    f,
                    "Output buffer length mismatch, expected 1 but got length {len}"
                )
            }
            NextBufferErrorKind::BufferMixMismatch { actual, expected } => {
                write!(
                    f,
                    "Buffer mix mismatch, expected {expected}, but got {actual}"
                )
            }
            NextBufferErrorKind::NoFreeBuffer => {
                write!(f, "No free buffer available")
            }
            NextBufferErrorKind::NoBuffers => {
                write!(f, "No buffers have been negotiated for the port")
            }
        }
    }
}

impl fmt::Debug for NextBufferError {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.kind.fmt(f)
    }
}

impl core::error::Error for NextBufferError {}

impl NextBufferError {
    #[inline]
    fn new(kind: NextBufferErrorKind) -> Self {
        Self { kind }
    }
}

#[derive(Debug)]
enum NextBufferErrorKind {
    NoData,
    NoBufferForMix { mix_id: MixId },
    InvalidBufferId { mix_id: MixId, id: i32, len: usize },
    OutputBufferMismatch { len: usize },
    BufferMixMismatch { expected: MixId, actual: MixId },
    NoFreeBuffer,
    NoBuffers,
}

/// The identifier of a port.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(transparent)]
pub struct PortId(u32);

impl PortId {
    /// Construct a new port identifier.
    pub fn new(id: u32) -> Self {
        Self(id)
    }

    /// Get the index of the port.
    ///
    /// Since it was constructed from a `usize`, it can always be safely coerced
    /// into one.
    pub fn index(self) -> usize {
        self.0 as usize
    }

    /// Subtract from the port identifier.
    pub fn wrapping_sub(self, rhs: u32) -> Self {
        Self(self.0.wrapping_sub(rhs))
    }
}

impl fmt::Display for PortId {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl FromStr for PortId {
    type Err = ParseIdError;

    #[inline]
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let Ok(id) = s.parse::<u32>() else {
            return Err(ParseIdError);
        };

        Ok(PortId(id))
    }
}

impl Writable for PortId {
    #[inline]
    fn write_into(&self, pod: &mut impl PodSink) -> Result<(), pod::Error> {
        pod.next()?.write(self.0)
    }
}

impl<'de> Readable<'de> for PortId {
    #[inline]
    fn read_from(pod: &mut impl PodStream<'de>) -> Result<Self, pod::Error> {
        let pod = pod.next()?;
        Ok(PortId(pod.read_sized::<u32>()?))
    }
}

/// The identifier of a mix.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
#[repr(transparent)]
pub struct MixId(u32);

impl MixId {
    /// The zero mix identifier.
    pub const ZERO: Self = Self(0);

    /// An invalid mix identifier.
    pub const INVALID: Self = Self(u32::MAX);

    /// Construct a new mix identifier.
    pub fn new(id: u32) -> Self {
        Self(id)
    }

    /// Convert the `MixId` into a `usize`.
    #[inline]
    pub(crate) fn index(self) -> usize {
        self.0 as usize
    }

    /// Convert the `MixId` into a `u32`.
    #[inline]
    pub(crate) fn into_u32(self) -> u32 {
        self.0
    }
}

impl fmt::Display for MixId {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl fmt::Debug for MixId {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0 == u32::MAX {
            write!(f, "MixId::INVALID")
        } else {
            f.write_fmt(format_args!("MixId({})", self.0))
        }
    }
}

impl Writable for MixId {
    #[inline]
    fn write_into(&self, pod: &mut impl PodSink) -> Result<(), pod::Error> {
        pod.next()?.write(self.0)
    }
}

impl<'de> Readable<'de> for MixId {
    #[inline]
    fn read_from(pod: &mut impl PodStream<'de>) -> Result<Self, pod::Error> {
        Ok(MixId(pod.next()?.read::<i32>()?.cast_unsigned()))
    }
}

/// A port parameter with associated flags.
#[non_exhaustive]
pub struct PortParam<B = DynamicBuf> {
    pub value: Object<B>,
    pub flags: u32,
}

impl<B> PortParam<B> {
    /// Construct a port parameter with empty flags.
    #[inline]
    pub fn new(value: Object<B>) -> Self {
        Self { value, flags: 0 }
    }

    /// Construct a port parameter with associated flags.
    #[inline]
    pub fn with_flags(value: Object<B>, flags: u32) -> Self {
        Self { value, flags }
    }
}

impl<B> From<Object<B>> for PortParam<B> {
    #[inline]
    fn from(value: Object<B>) -> Self {
        Self::new(value)
    }
}

impl<B> fmt::Debug for PortParam<B>
where
    B: AsSlice,
{
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PortParam")
            .field("value", &self.value)
            .field("flags", &self.flags)
            .finish()
    }
}

/// A set of allocated buffers for a port.
pub struct PortBuffers {
    /// The buffers associated with the port.
    pub(crate) buffers: Vec<Buffers>,
}

impl PortBuffers {
    /// Construct a new set of buffers with a pre-determined size of mixes.
    #[inline]
    pub fn new(direction: Direction) -> Self {
        Self {
            buffers: Vec::new(),
        }
    }
}

impl PortBuffers {
    /// The given mix id has been removed, so clear any reservations that are present on it.
    pub(crate) fn free_all(&self, mix_id: MixId) {
        for buf in &self.buffers {
            for b in &buf.buffers {
                b.clear_mix(mix_id);
            }
        }
    }
}

/// An allocated input buffer.
#[must_use = "In order for the input buffer to be usable again you must call `need_data`"]
pub struct PortInputBuffer<'a> {
    /// The mix whose IO area this buffer was read from.
    mix: &'a PortMixInner,
    /// The slot within the mix's IO area that was read.
    slot: usize,
    /// The buffer that is being read.
    buffer: &'a Buffer,
}

impl<'a> PortInputBuffer<'a> {
    /// Access the associated incoming buffer.
    ///
    /// Borrows the port rather than this handle, so the region it yields stays
    /// valid for the cycle rather than only for as long as this handle is held.
    pub fn buffer(&self) -> &'a Buffer {
        self.buffer
    }

    /// Mark the input buffer as needing more data.
    ///
    /// # Safety
    ///
    /// This hands the slot back to the peer, which is then free to write into
    /// the buffer again. The caller must be finished reading it, including
    /// through anything obtained from [`PortInputBuffer::buffer`], which
    /// deliberately borrows the *port* rather than this handle and so outlives
    /// the call. Reading through such a region afterwards is a read of memory
    /// the peer owns again.
    pub unsafe fn need_data(self) {
        self.mix.replace_status(self.slot, flags::Status::NEED_DATA);
    }
}

/// The outcome of handing a finished block to the peers of an output port.
///
/// Returned by [`PortOutputBuffer::have_data`] so a caller can meter how the
/// handover actually went, which is not otherwise observable: publishing into a
/// slot is unconditional, so a peer that never read the previous block leaves no
/// trace behind unless the displaced status is inspected.
#[derive(Debug, Default, Clone, Copy)]
#[non_exhaustive]
pub struct Handover {
    /// The number of peer mixes the block was published to.
    pub peers: u32,
    /// The number of peer mixes whose *previous* block was still marked
    /// `HAVE_DATA` when this one was published.
    ///
    /// That peer never consumed the block sitting in the slot, so a whole cycle
    /// of audio was overwritten before it was ever read. A consumer that cannot
    /// keep up with the graph -- a bluetooth sink is the usual case -- shows up
    /// here and nowhere else, since the pool never runs dry and no buffer is
    /// ever missing.
    pub stalled: u32,
}

/// An output buffer related to a port.
#[must_use = "In order for the output buffer to be used, `have_data` must be called"]
pub struct PortOutputBuffer<'a> {
    mixes: &'a [PortMixInner],
    buffers: &'a Buffers,
    buf: &'a Buffer,
    /// The graph cycle this buffer was acquired for, which selects the slot of
    /// an async IO area.
    cycle: u32,
}

impl PortOutputBuffer<'_> {
    /// Access the underlying buffer.
    ///
    /// # Safety
    ///
    /// The caller must ensure that the port buffers and mixes this buffer is
    /// associated with have not been changed.
    #[inline]
    pub fn buffer(&self) -> &Buffer {
        self.buf
    }

    /// Return the buffer to the pool without handing it to any peer.
    ///
    /// [`Port::next_output`] reserved this buffer against every mix, so all of
    /// those reservations have to come back or the buffer is lost for the
    /// lifetime of the port.
    fn clear(&mut self) {
        for mix in self.mixes {
            self.buffers.free_output(mix.mix_id, self.buf.id);
        }
    }

    /// Mark the current buffer as having data.
    ///
    /// Returns a [`Handover`] describing how the publish went, so a caller can
    /// meter peers that are failing to keep up.
    ///
    /// # Safety
    ///
    /// The caller must ensure that the port buffers and mixes this buffer is
    /// associated with have not been changed.
    pub fn have_data(self) -> Handover {
        // Prevent the reference from being dropped, since we implement the
        // freeing inline here as we are iterating over mixes.
        let this = ManuallyDrop::new(self);

        let mut handover = Handover::default();

        for mix in this.mixes {
            let slot = mix.slot(this.cycle);

            // The buffer id has to land before the status that advertises it,
            // or a peer can observe HAVE_DATA pointing at the previous buffer.
            let buffer_id = mix.replace_buffer_id(slot, this.buf.id as i32);
            let previous = mix.replace_status(slot, flags::Status::HAVE_DATA);

            handover.peers += 1;

            // The slot still advertised the previous block, so the peer never
            // took it and it is being overwritten unread. Distinct from an
            // exhausted pool: a buffer was available and the handover itself
            // succeeded, only nobody consumed the last one.
            if previous & flags::Status::HAVE_DATA {
                handover.stalled += 1;
            }

            // Whatever buffer id we just displaced is no longer reachable by
            // the peer through this slot, so its reservation on this mix is
            // released -- the same unconditional recycle pipewire-jack performs
            // at the top of `get_buffer_output`. Ids the peer handed back
            // explicitly were already recycled and left as `-1`, so this cannot
            // release the same buffer twice.
            if let Ok(buffer_id) = u32::try_from(buffer_id) {
                this.buffers.free_output(mix.mix_id, buffer_id);
            }
        }

        handover
    }
}

impl Drop for PortOutputBuffer<'_> {
    #[inline]
    fn drop(&mut self) {
        self.clear();
    }
}

/// A mix's IO area, either a single synchronous slot or an async double slot.
pub(crate) enum MixIo {
    /// A single `SPA_IO_Buffers` area handed over within one cycle.
    Sync(Region<ffi::IoBuffers>),
    /// A `SPA_IO_AsyncBuffers` area whose two slots alternate by cycle, so the
    /// reader and writer are decoupled by a cycle.
    Async(Region<ffi::IoAsyncBuffers>),
}

/// The IO area for a port.
///
/// This is keyed by mix, since it might refer to multiple links.
pub(crate) struct PortMixInner {
    /// The mix identifier.
    pub(crate) mix_id: MixId,
    /// The direction of the port this mix belongs to.
    ///
    /// An async IO area is shared verbatim between the two ends of a link, and
    /// which of its two slots a given end touches in a cycle is decided by that
    /// end's own direction. See [`PortMixInner::slot`].
    pub(crate) direction: Direction,
    /// The IO area (synchronous or async).
    pub(crate) io: MixIo,
    /// Whether this mix has ever handed a block over.
    ///
    /// **A source that has never produced anything cannot have dropped
    /// anything.** A mix exists from the moment `port_set_io` maps its IO area,
    /// which is before `use_buffers` has given it any buffers and well before
    /// the peer node has run a cycle — and an async area decouples the two ends
    /// by a cycle besides ([`PortMixInner::slot`]), so the first cycle after any
    /// link is unconditionally empty. Read as a missed block, every source
    /// starting up looked like an xrun.
    ///
    /// Latched rather than counted: it answers *starting up* against *stalled*,
    /// and the distinction only has one edge. It lives on the IO area rather
    /// than beside the port because a re-link maps a new area, and a new link
    /// starting up is exactly what should read as starting up again.
    pub(crate) delivered: AtomicBool,
}

impl PortMixInner {
    /// The slot this end of the link touches during graph `cycle`.
    ///
    /// `spa_io_async_buffers` decouples the two ends by a cycle: writers write
    /// to `(cycle + 1) & 1` and readers read from `cycle & 1`, so the block
    /// written in one cycle is picked up in the next. Since an output port is
    /// the writer and an input port the reader, the slot follows from the
    /// port's own direction.
    ///
    /// A synchronous area has a single slot, and the result is ignored.
    #[inline]
    fn slot(&self, cycle: u32) -> usize {
        match self.direction {
            Direction::Input => (cycle & 1) as usize,
            Direction::Output => ((cycle & 1) ^ 1) as usize,
        }
    }

    /// Atomically read the status flags of the given slot.
    ///
    /// The status is the handover flag for the whole IO area, so it is read and
    /// written atomically to order it against the buffer id beside it and the
    /// audio data it refers to.
    #[inline]
    fn status(&self, slot: usize) -> Status {
        unsafe {
            match &self.io {
                MixIo::Sync(r) => atomic!(r, status).load(),
                MixIo::Async(r) => atomic!(r, buffers[slot].status).load(),
            }
        }
    }

    /// Atomically read the buffer id of the given slot.
    #[inline]
    fn buffer_id(&self, slot: usize) -> i32 {
        unsafe {
            match &self.io {
                MixIo::Sync(r) => atomic!(r, buffer_id).load(),
                MixIo::Async(r) => atomic!(r, buffers[slot].buffer_id).load(),
            }
        }
    }

    /// Atomically replace the status flags of the given slot, returning the old.
    #[inline]
    fn replace_status(&self, slot: usize, value: Status) -> Status {
        unsafe {
            match &self.io {
                MixIo::Sync(r) => atomic!(r, status).swap(value),
                MixIo::Async(r) => atomic!(r, buffers[slot].status).swap(value),
            }
        }
    }

    /// Atomically replace the buffer id of the given slot, returning the old.
    #[inline]
    fn replace_buffer_id(&self, slot: usize, value: i32) -> i32 {
        unsafe {
            match &self.io {
                MixIo::Sync(r) => atomic!(r, buffer_id).swap(value),
                MixIo::Async(r) => atomic!(r, buffers[slot].buffer_id).swap(value),
            }
        }
    }

    /// Atomically write the buffer id of the given slot.
    #[inline]
    fn write_buffer_id(&self, slot: usize, value: i32) {
        unsafe {
            match &self.io {
                MixIo::Sync(r) => atomic!(r, buffer_id).store(value),
                MixIo::Async(r) => atomic!(r, buffers[slot].buffer_id).store(value),
            }
        }
    }

    /// Free the backing region of this mix.
    #[inline]
    pub(crate) fn free(self, memory: &mut Memory) {
        match self.io {
            MixIo::Sync(region) => memory.free(region),
            MixIo::Async(region) => memory.free(region),
        }
    }

    /// For each slot marked `NEED_DATA` holding a valid buffer id, clear the id
    /// (so it is only recycled once) and invoke `f` with it. A synchronous area
    /// has a single slot; an async area has both checked.
    #[inline]
    fn recycle(&self, mut f: impl FnMut(usize)) {
        let slots: &[usize] = match &self.io {
            MixIo::Sync(_) => &[0],
            MixIo::Async(_) => &[0, 1],
        };

        for &slot in slots {
            if self.status(slot) & Status::NEED_DATA
                && let Ok(buffer_id) = usize::try_from(self.buffer_id(slot))
            {
                self.write_buffer_id(slot, -1);
                f(buffer_id);
            }
        }
    }
}

/// The IO area for a port.
///
/// This is keyed by mix, since it might refer to multiple links.
pub struct PortMix<'a> {
    mix: &'a PortMixInner,
    buffers: &'a [Buffers],
}

impl<'a> PortMix<'a> {
    /// Access the associated mix id.
    #[inline]
    pub fn id(&self) -> MixId {
        self.mix.mix_id
    }

    /// Test if the given mix has data available for the given graph `cycle`.
    ///
    /// For a synchronous area the cycle is ignored; for an async area it selects
    /// the slot this end reads from.
    pub fn have_data(&self, cycle: u32) -> bool {
        let slot = self.mix.slot(cycle);
        self.mix.status(slot) & Status::HAVE_DATA
    }

    /// Whether `use_buffers` has given this mix anything to hand over yet.
    ///
    /// The IO area arrives first and the buffers after it, so a mix can be
    /// listed and still have nothing behind it. That window is a setup state
    /// rather than a missed block, and it is also the one in which
    /// [`Self::next_input`] would answer `NoBufferForMix` — an error, where the
    /// caller wants a not-yet.
    ///
    /// An **input** port's question. An output port's buffers are one set keyed
    /// `MixId::INVALID` and shared by every mix, so this reads false for all of
    /// them; [`Port::next_output`] is where that side asks.
    pub fn is_negotiated(&self) -> bool {
        self.buffers.iter().any(|b| b.mix_id == self.mix.mix_id)
    }

    /// Whether this mix has ever handed a block over.
    ///
    /// **A source that has never produced anything cannot have dropped
    /// anything**, so until this answers `true` an empty cycle is a source
    /// starting up rather than one that fell behind. Latched on the IO area, so
    /// a re-link starts over: a new link starting up is starting up.
    pub fn has_delivered(&self) -> bool {
        self.mix.delivered.load(Ordering::Relaxed)
    }

    /// Get the next input buffer for the given graph `cycle`.
    ///
    /// The caller should check that the mix has data with
    /// [`PortMix::have_data`] before calling this function to avoid errors.
    ///
    /// The buffer borrows the port rather than this handle, so a caller may
    /// hold it while walking on to the next mix, which is what lets an input
    /// block be lent out and only reclaimed once the reader is done with it.
    pub fn next_input(&self, cycle: u32) -> Result<PortInputBuffer<'a>, NextBufferError> {
        use NextBufferErrorKind::*;

        let slot = self.mix.slot(cycle);

        if !(self.mix.status(slot) & Status::HAVE_DATA) {
            return Err(NextBufferError::new(NoData));
        }

        // Look up the buffer that is associated with the mix.
        let Some(b) = self.buffers.iter().find(|b| b.mix_id == self.mix.mix_id) else {
            return Err(NextBufferError::new(NoBufferForMix {
                mix_id: self.mix.mix_id,
            }));
        };

        let id = self.mix.buffer_id(slot);

        if let Ok(index) = usize::try_from(id)
            && let Some(buffer) = b.buffers.get(index)
        {
            // Latched here rather than by the caller: this is the one place a
            // block actually changes hands, so every reader gets the same answer
            // out of `has_delivered` without having to remember to say so.
            self.mix.delivered.store(true, Ordering::Relaxed);

            return Ok(PortInputBuffer {
                buffer,
                mix: self.mix,
                slot,
            });
        }

        Err(NextBufferError::new(InvalidBufferId {
            mix_id: self.mix.mix_id,
            id,
            len: b.buffers.len(),
        }))
    }
}

/// The definition of a port.
#[non_exhaustive]
pub struct Port {
    /// The direction of the port.
    pub direction: Direction,
    /// Identifier of the port, unique per direction.
    pub id: PortId,
    /// List of available buffers for the port.
    pub(crate) buffers: PortBuffers,
    /// The IO clock region for the port.
    pub(crate) io_clock: Option<Region<ffi::IoClock>>,
    /// The IO position region for the port.
    pub(crate) io_position: Option<Region<ffi::IoPosition>>,
    /// The IO buffers region for the port.
    pub(crate) mixes: Vec<PortMixInner>,
    /// The mix information for the port.
    ///
    /// This tells you the peers are connected to the port.
    pub(crate) mix_info: PortMixInfo,
    pub props: Properties,
    pub params: Parameters,
    /// Indicates that the port is destroyed.
    pub(crate) destroyed: bool,
}

impl Port {
    /// Free all memory associated with port and clear collections.
    pub(crate) fn free_with(&mut self, memory: &mut Memory) {
        for buffer in self.buffers.buffers.drain(..) {
            for b in buffer.buffers {
                for meta in b.metas {
                    memory.free(meta.region);
                }

                for data in b.datas {
                    memory.free(data.region);
                    memory.free(data.chunk);
                }
            }
        }

        memory.free_iter(self.io_clock.take());
        memory.free_iter(self.io_position.take());

        for mix in self.mixes.drain(..) {
            mix.free(memory);
        }

        self.mix_info.clear();
        self.props.clear();
        self.params.clear();
    }

    fn destroyed(direction: Direction, id: PortId) -> Self {
        Self::inner(direction, id, true)
    }

    fn new(direction: Direction, id: PortId) -> Self {
        Self::inner(direction, id, false)
    }

    #[inline]
    fn inner(direction: Direction, id: PortId, destroyed: bool) -> Self {
        Self {
            direction,
            id,
            buffers: PortBuffers::new(direction),
            io_clock: None,
            io_position: None,
            mixes: Vec::new(),
            props: Properties::new(),
            params: Parameters::new(),
            mix_info: PortMixInfo::default(),
            destroyed,
        }
    }

    /// Get the next free buffer in the set for the given graph `cycle`.
    ///
    /// The cycle selects the slot of an async IO area, so the buffer can only be
    /// handed over for the cycle it was acquired for.
    pub fn next_output(&self, cycle: u32) -> Result<PortOutputBuffer<'_>, NextBufferError> {
        let buffers = match &self.buffers.buffers[..] {
            [] => {
                return Err(NextBufferError::new(NextBufferErrorKind::NoBuffers));
            }
            [buffers] => buffers,
            buffers => {
                return Err(NextBufferError::new(
                    NextBufferErrorKind::OutputBufferMismatch { len: buffers.len() },
                ));
            }
        };

        // The buffer is not configured as an output buffer.
        if buffers.mix_id != MixId::INVALID {
            return Err(NextBufferError::new(
                NextBufferErrorKind::BufferMixMismatch {
                    expected: MixId::INVALID,
                    actual: buffers.mix_id,
                },
            ));
        }

        let Some(buf) = buffers.buffers.iter().find(|b| b.is_free()) else {
            return Err(NextBufferError::new(NextBufferErrorKind::NoFreeBuffer));
        };

        buf.insert_mixes(self.mixes.iter().map(|m| m.mix_id));

        Ok(PortOutputBuffer {
            mixes: &self.mixes,
            buffers,
            buf,
            cycle,
        })
    }

    /// Iterate over mixes.
    pub fn mixes(&self) -> Mixes<'_> {
        Mixes {
            iter: self.mixes.iter(),
            buffers: &self.buffers.buffers,
        }
    }

    /// Reclaim every output buffer a peer has handed back.
    pub(crate) fn recycle_output_buffers(&self) {
        for buf in &self.buffers.buffers {
            // Recycle buffers before we try and acquire a new one.
            for mix in &self.mixes {
                mix.recycle(|buffer_id| {
                    if let Some(buf) = buf.buffers.get(buffer_id) {
                        buf.clear_mix(mix.mix_id);
                    }
                });
            }
        }
    }

    /// Take the modified state of the port.
    #[inline]
    pub(crate) fn is_modified(&self) -> bool {
        self.props.is_modified() || self.params.is_modified()
    }

    /// Replace the current set of buffers for this port.
    #[inline]
    #[tracing::instrument(skip(self, f, buffers), fields(port_id = ?self.id, mix_id = ?buffers.mix_id), ret(level = Level::TRACE))]
    pub(crate) fn replace_buffers(&mut self, mut buffers: Buffers, mut f: impl FnMut(Buffers)) {
        // Fox INVALID mix id, the provided buffer applies to all mixes.
        if buffers.mix_id == MixId::INVALID {
            for buf in self.buffers.buffers.drain(..) {
                f(buf);
            }

            self.buffers.buffers.push(buffers);
        } else {
            for buf in self
                .buffers
                .buffers
                .extract_if(.., |b| b.mix_id == buffers.mix_id)
            {
                f(buf);
            }

            self.buffers.buffers.push(buffers);
        }
    }
}

pub struct PortMixInfoPeer {
    /// The identifier of the mix.
    pub mix_id: MixId,
    /// The connected peer.
    pub peer_id: PortId,
    /// The properties of the peer.
    pub props: Properties,
}

#[derive(Default)]
pub struct PortMixInfo {
    peers: Vec<PortMixInfoPeer>,
}

impl PortMixInfo {
    /// Insert a peer ID for the given mix.
    #[inline]
    pub fn insert(&mut self, mix_id: MixId, peer_id: PortId, props: Properties) {
        self.peers.push(PortMixInfoPeer {
            mix_id,
            peer_id,
            props,
        });
    }

    /// Remove a peer ID for the given mix.
    #[inline]
    pub fn remove(&mut self, mix_id: MixId) {
        self.peers.retain(|peer| peer.mix_id != mix_id);
    }

    /// Clear mix info.
    #[inline]
    pub fn clear(&mut self) {
        self.peers.clear();
    }
}

macro_rules! by_dir {
    ($self:expr, $dir:expr, &mut $field:ident) => {
        match $dir {
            Direction::Input => &mut $self.inputs.$field,
            Direction::Output => &mut $self.outputs.$field,
        }
    };

    ($self:expr, $dir:expr, &$field:ident) => {
        match $dir {
            Direction::Input => &$self.inputs.$field,
            Direction::Output => &$self.outputs.$field,
        }
    };
}

#[derive(Default)]
struct PortsData {
    ports: Vec<Port>,
    removed: Vec<PortId>,
    recycled: VecDeque<PortId>,
}

#[derive(Default)]
pub struct Ports {
    inputs: PortsData,
    outputs: PortsData,
}

impl Ports {
    /// Construct a new collection of ports.
    #[inline]
    pub(crate) fn new() -> Self {
        Self {
            inputs: PortsData::default(),
            outputs: PortsData::default(),
        }
    }

    /// Iterate over input ports.
    #[inline]
    pub fn input_ports(&self) -> InputPorts<'_> {
        InputPorts {
            iter: self.inputs.ports.iter(),
        }
    }

    /// Get an input port by id.
    #[inline]
    pub fn input_port(&self, id: PortId) -> Result<&Port, MissingPort> {
        let Some(port) = self.inputs.ports.get(id.index()) else {
            return Err(MissingPort { id });
        };

        if port.destroyed {
            return Err(MissingPort { id });
        }

        Ok(port)
    }

    /// Iterate over input ports.
    #[inline]
    pub fn output_ports(&self) -> OutputPorts<'_> {
        OutputPorts {
            iter: self.outputs.ports.iter(),
        }
    }

    /// Get an output port by id.
    #[inline]
    pub fn output_port(&self, id: PortId) -> Result<&Port, MissingPort> {
        let Some(port) = self.outputs.ports.get(id.index()) else {
            return Err(MissingPort { id });
        };

        if port.destroyed {
            return Err(MissingPort { id });
        }

        Ok(port)
    }

    /// Ports to remove.
    #[inline]
    pub fn removed(&mut self) -> impl Iterator<Item = (Direction, PortId)> + '_ {
        let a = self
            .inputs
            .removed
            .drain(..)
            .map(|id| (Direction::Input, id));

        let b = self
            .outputs
            .removed
            .drain(..)
            .map(|id| (Direction::Output, id));

        a.chain(b)
    }

    /// Iterate over all ports.
    #[inline]
    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut Port> {
        self.inputs
            .ports
            .iter_mut()
            .chain(self.outputs.ports.iter_mut())
    }

    /// Insert a new port in the specified direction and return the inserted
    /// port for configuration.
    pub fn insert(&mut self, direction: Direction) -> Result<&mut Port> {
        let ports = by_dir!(self, direction, &mut ports);

        match by_dir!(self, direction, &mut recycled).pop_front() {
            Some(id) => {
                let Some(port) = ports.get_mut(id.index()) else {
                    bail!(
                        "Tried to reused port {id} in direction {direction:?}, but it does not exist"
                    );
                };

                if !port.destroyed {
                    bail!(
                        "Tried to reused port {id} in direction {direction:?}, but it is not destroyed"
                    );
                }

                port.destroyed = false;
                Ok(port)
            }
            None => {
                let Ok(id) = u32::try_from(ports.len()) else {
                    bail!("Too many ports in {direction:?} direction");
                };

                let id = PortId::new(id);
                let mut port = Port::new(direction, id);
                ports.push(port);
                Ok(&mut ports[id.index()])
            }
        }
    }

    /// Remove and return the specified port.
    ///
    /// Returns a boolean indicating that the port was removed.
    pub fn remove(&mut self, direction: Direction, id: PortId) -> bool {
        let ports = by_dir!(self, direction, &mut ports);

        let Some(port) = ports.get_mut(id.index()) else {
            return false;
        };

        port.destroyed = true;
        by_dir!(self, direction, &mut removed).push(id);
        by_dir!(self, direction, &mut recycled).push_back(id);
        true
    }

    /// Get a port.
    pub fn get(&self, direction: Direction, id: PortId) -> Result<&Port> {
        let ports = by_dir!(self, direction, &ports);

        let Some(port) = ports.get(id.index()) else {
            bail!("Port {id} not found in {direction:?} ports");
        };

        Ok(port)
    }

    /// Get a port mutably.
    pub fn get_mut(&mut self, direction: Direction, id: PortId) -> Result<&mut Port> {
        let ports = by_dir!(self, direction, &mut ports);

        let Some(port) = ports.get_mut(id.index()) else {
            bail!("Port {id} not found in {direction:?} ports");
        };

        Ok(port)
    }
}

macro_rules! port_iter {
    ($name:ident<$lt:lifetime>, $item:ty, |$ident:ident| $filter:expr) => {
        impl<$lt> Iterator for $name<$lt> {
            type Item = &$lt $item;

            #[inline]
            fn next(&mut self) -> Option<Self::Item> {
                loop {
                    let $ident = self.iter.next()?;

                    if $filter {
                        return Some($ident);
                    }
                }
            }

            #[inline]
            fn size_hint(&self) -> (usize, Option<usize>) {
                let (lower, upper) = self.iter.size_hint();
                (0, upper)
            }
        }

        impl<$lt> DoubleEndedIterator for $name<$lt> {
            #[inline]
            fn next_back(&mut self) -> Option<Self::Item> {
                loop {
                    let $ident = self.iter.next_back()?;

                    if $filter {
                        return Some($ident);
                    }
                }
            }
        }
    };
}

/// Iterator over output ports.
///
/// See [`Ports::output_ports()`].
pub struct InputPorts<'a> {
    iter: slice::Iter<'a, Port>,
}

port_iter!(InputPorts<'a>, Port, |port| !port.destroyed);

/// Iterator over input ports.
///
/// See [`Ports::input_ports()`].
pub struct OutputPorts<'a> {
    iter: std::slice::Iter<'a, Port>,
}

port_iter!(OutputPorts<'a>, Port, |port| !port.destroyed);

/// Iterator over port mixes.
///
/// See [`Ports::mixes()`].
pub struct Mixes<'a> {
    iter: slice::Iter<'a, PortMixInner>,
    buffers: &'a [Buffers],
}

impl<'a> Iterator for Mixes<'a> {
    type Item = PortMix<'a>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        Some(PortMix {
            mix: self.iter.next()?,
            buffers: self.buffers,
        })
    }

    #[inline]
    fn nth(&mut self, n: usize) -> Option<Self::Item> {
        Some(PortMix {
            mix: self.iter.nth(n)?,
            buffers: self.buffers,
        })
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        self.iter.size_hint()
    }
}

impl<'a> DoubleEndedIterator for Mixes<'a> {
    #[inline]
    fn next_back(&mut self) -> Option<Self::Item> {
        Some(PortMix {
            mix: self.iter.next_back()?,
            buffers: self.buffers,
        })
    }

    #[inline]
    fn nth_back(&mut self, n: usize) -> Option<Self::Item> {
        Some(PortMix {
            mix: self.iter.nth_back(n)?,
            buffers: self.buffers,
        })
    }
}

impl<'a> ExactSizeIterator for Mixes<'a> {}
