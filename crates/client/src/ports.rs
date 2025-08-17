use core::fmt;
use core::marker::PhantomData;
use core::mem::{self, ManuallyDrop};
use core::ptr::NonNull;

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
use protocol::consts::{self, Direction};
use protocol::flags::{ParamFlags, Status};
use protocol::id;
use protocol::{ffi, flags, object};
use tracing::Level;

use crate::Parameters;
use crate::buffer::Buffer;
use crate::ptr::volatile;
use crate::{Buffers, Region};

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
    /// Test if the error is due to there being no free buffers.
    #[inline]
    pub fn no_free_buffer(&self) -> bool {
        matches!(self.kind, NextBufferErrorKind::NoFreeBuffer)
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
    buffers: Vec<Buffers>,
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
    /// The IO buffers for the port.
    region: Region<ffi::IoBuffers>,
    /// The buffer that is being read.
    buffer: &'a Buffer,
}

impl PortInputBuffer<'_> {
    /// Access the associated incoming buffer.
    pub fn buffer(&self) -> &Buffer {
        self.buffer
    }

    /// Mark the input buffer as needing more data.
    pub unsafe fn need_data(self) {
        unsafe { volatile!(self.region, status).replace(flags::Status::NEED_DATA) };
    }
}

/// An output buffer related to a port.
#[must_use = "In order for the output buffer to be used, `have_data` must be called"]
pub struct PortOutputBuffer<'a> {
    mixes: &'a [PortMixInner],
    buffers: &'a Buffers,
    buf: &'a Buffer,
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

    fn clear(&mut self) {
        for mix in self.mixes {
            let status = unsafe { volatile!(mix.region, status).read() };

            if !(status & Status::NEED_DATA) && !(status & Status::OK) {
                self.buffers.free_output(mix.mix_id, self.buf.id);
            }
        }
    }

    /// Mark the current buffer as having data.
    ///
    /// # Safety
    ///
    /// The caller must ensure that the port buffers and mixes this buffer is
    /// associated with have not been changed.
    pub fn have_data(self) {
        // Prevent the reference from being dropped, since we implement the
        // freeing inline here as we are iterating over mixes.
        let this = ManuallyDrop::new(self);

        // SAFETY: Calling this function is unsafe.
        unsafe {
            // Associate the current buffer with active peer mixes.
            for mix in this.mixes {
                let status = volatile!(mix.region, status).read();

                if !(status & Status::NEED_DATA) && !(status & Status::OK) {
                    this.buffers.free_output(mix.mix_id, this.buf.id);
                    continue;
                }

                let (buffer_id, status) = unsafe {
                    let buffer_id = volatile!(mix.region, buffer_id).replace(this.buf.id as i32);
                    let status = volatile!(mix.region, status).replace(flags::Status::HAVE_DATA);
                    (buffer_id, status)
                };

                if status & Status::NEED_DATA
                    && let Ok(buffer_id) = u32::try_from(buffer_id)
                {
                    this.buffers.free_output(mix.mix_id, buffer_id);
                }
            }
        }
    }
}

impl Drop for PortOutputBuffer<'_> {
    #[inline]
    fn drop(&mut self) {
        self.clear();
    }
}

/// The IO area for a port.
///
/// This is keyed by mix, since it might refer to multiple links.
pub(crate) struct PortMixInner {
    /// The mix identifier.
    pub(crate) mix_id: MixId,
    /// The memory region.
    pub(crate) region: Region<ffi::IoBuffers>,
}

/// The IO area for a port.
///
/// This is keyed by mix, since it might refer to multiple links.
pub struct PortMix<'a> {
    mix: &'a PortMixInner,
    buffers: &'a [Buffers],
}

impl PortMix<'_> {
    /// Access the associated mix id.
    #[inline]
    pub fn id(&self) -> MixId {
        self.mix.mix_id
    }

    /// Test if the given mix has data.
    pub fn have_data(&self) -> bool {
        let status = unsafe { volatile!(self.mix.region, status).read() };
        status & Status::HAVE_DATA
    }

    /// Get the next input buffer.
    ///
    /// The caller should check that the mix has data with
    /// [`PortMix::have_data`] before calling this function to avoid errors.
    pub fn next_input(&self) -> Result<PortInputBuffer<'_>, NextBufferError> {
        use NextBufferErrorKind::*;

        if !self.have_data() {
            return Err(NextBufferError::new(NoData));
        }

        // Look up the buffer that is associated with the mix.
        let Some(b) = self.buffers.iter().find(|b| b.mix_id == self.mix.mix_id) else {
            return Err(NextBufferError::new(NoBufferForMix {
                mix_id: self.mix.mix_id,
            }));
        };

        let id = unsafe { volatile!(self.mix.region, buffer_id).read() };

        if let Ok(index) = usize::try_from(id)
            && let Some(buffer) = b.buffers.get(index)
        {
            return Ok(PortInputBuffer {
                buffer,
                region: self.mix.region.clone(),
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
}

impl Port {
    fn new(direction: Direction, id: PortId) -> Self {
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
        }
    }

    /// Get the next free buffer in the set.
    pub fn next_output(&self) -> Result<PortOutputBuffer<'_>, NextBufferError> {
        let buffers = match &self.buffers.buffers[..] {
            [] => {
                return Err(NextBufferError::new(NextBufferErrorKind::NoFreeBuffer));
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

        let buf = 'buf: {
            let Some(buf) = buffers.buffers.iter().filter(|b| b.is_free()).next() else {
                return Err(NextBufferError::new(NextBufferErrorKind::NoFreeBuffer));
            };

            buf.insert_mixes(self.mixes.iter().map(|m| m.mix_id));
            buf
        };

        Ok(PortOutputBuffer {
            mixes: &self.mixes,
            buffers,
            buf,
        })
    }

    /// Iterate over mixes.
    pub fn mixes(&self) -> Mixes<'_> {
        Mixes {
            iter: self.mixes.iter(),
            buffers: &self.buffers.buffers,
        }
    }

    /// Free all output buffers.
    pub(crate) fn recycle_output_buffers(&self) {
        for buf in &self.buffers.buffers {
            // Recycle buffers before we try and acquire a new one.
            for mix in &self.mixes {
                // SAFETY: The I/O region is presumably valid here.
                let io = unsafe { mix.region.read() };

                if io.status & Status::NEED_DATA
                    && let Ok(buffer_id) = usize::try_from(io.buffer_id)
                {
                    // Ensure we only free it once.
                    unsafe {
                        volatile!(mix.region, buffer_id).write(-1);
                    }

                    if let Some(buf) = buf.buffers.get(buffer_id) {
                        buf.clear_mix(mix.mix_id);
                    }
                }
            }
        }
    }

    /// Free all output buffers.
    pub(crate) fn reset_ports(&self) {
        for buf in &self.buffers.buffers {
            // Recycle buffers before we try and acquire a new one.
            for mix in &self.mixes {
                // SAFETY: The I/O region is presumably valid here.
                let io = unsafe { mix.region.read() };

                if io.status & Status::NEED_DATA
                    && let Ok(buffer_id) = usize::try_from(io.buffer_id)
                {
                    // Ensure we only free it once.
                    unsafe {
                        volatile!(mix.region, buffer_id).write(-1);
                    }

                    if let Some(buf) = buf.buffers.get(buffer_id) {
                        buf.clear_mix(mix.mix_id);
                    }
                }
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
    pub fn insert(&mut self, mix_id: MixId, peer_id: PortId, props: Properties) {
        self.peers.push(PortMixInfoPeer {
            mix_id,
            peer_id,
            props,
        });
    }

    /// Remove a peer ID for the given mix.
    pub fn remove(&mut self, mix_id: MixId) {
        self.peers.retain(|peer| peer.mix_id != mix_id);
    }
}

macro_rules! get_direction_mut {
    ($self:expr, $dir:expr) => {
        match $dir {
            Direction::INPUT => Ok(&mut $self.input_ports),
            Direction::OUTPUT => Ok(&mut $self.output_ports),
            dir => Err(anyhow::anyhow!("Unknown port direction: {dir}")),
        }
    };
}

#[derive(Default)]
pub struct Ports {
    input_ports: Vec<Port>,
    input_ports_old_len: usize,
    output_ports: Vec<Port>,
    output_ports_old_len: usize,
}

impl Ports {
    /// Construct a new collection of ports.
    #[inline]
    pub(crate) fn new() -> Self {
        Self {
            input_ports: Vec::new(),
            input_ports_old_len: 0,
            output_ports: Vec::new(),
            output_ports_old_len: 0,
        }
    }

    /// Iterate over input ports.
    #[inline]
    pub fn input_ports(&self) -> InputPorts<'_> {
        InputPorts {
            iter: self.input_ports.iter(),
        }
    }

    /// Get an input port by id.
    #[inline]
    pub fn input_port(&self, id: PortId) -> Result<&Port, MissingPort> {
        let Some(port) = self.input_ports.get(id.index()) else {
            return Err(MissingPort { id });
        };

        Ok(port)
    }

    /// Iterate over input ports.
    #[inline]
    pub fn output_ports(&self) -> OutputPorts<'_> {
        OutputPorts {
            iter: self.output_ports.iter(),
        }
    }

    /// Get an output port by id.
    #[inline]
    pub fn output_port(&self, id: PortId) -> Result<&Port, MissingPort> {
        let Some(port) = self.output_ports.get(id.index()) else {
            return Err(MissingPort { id });
        };

        Ok(port)
    }

    /// Ports to remove.
    #[inline]
    pub fn removed(&mut self) -> impl Iterator<Item = (Direction, PortId)> + '_ {
        let output_len = mem::replace(&mut self.output_ports_old_len, self.output_ports.len());
        let input_len = mem::replace(&mut self.input_ports_old_len, self.input_ports.len());
        let a = (self.output_ports.len()..output_len)
            .map(|n| (Direction::OUTPUT, PortId::new(n as u32)));
        let b =
            (self.input_ports.len()..input_len).map(|n| (Direction::INPUT, PortId::new(n as u32)));
        a.chain(b)
    }

    /// Iterate over all ports.
    #[inline]
    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut Port> {
        self.input_ports
            .iter_mut()
            .chain(self.output_ports.iter_mut())
    }

    /// Insert a new port in the specified direction and return the inserted
    /// port for configuration.
    pub fn insert(&mut self, direction: Direction) -> Result<&mut Port> {
        let ports = get_direction_mut!(self, direction)?;

        let Ok(id) = u32::try_from(ports.len()) else {
            bail!("Too many ports in {direction:?} direction");
        };

        let id = PortId(id);
        let mut port = Port::new(direction, id);
        ports.push(port);
        Ok(&mut ports[id.index()])
    }

    /// Remove and return the specified port.
    pub fn remove(&mut self, direction: Direction, id: PortId) -> Result<Port> {
        let ports = get_direction_mut!(self, direction)?;

        if id.index() >= ports.len() {
            bail!("Port {id} not found in {direction:?} ports");
        }

        let len = ports.len();

        let old_len = match direction {
            Direction::INPUT => &mut self.input_ports_old_len,
            Direction::OUTPUT => &mut self.output_ports_old_len,
            _ => bail!("Unknown port direction: {direction:?}"),
        };

        *old_len = (*old_len).max(len);
        let port = ports.remove(id.index());

        // Need to mark all the subsequent ports as modified to ensure they are
        // updated.
        for port in ports.get_mut(id.index()..).into_iter().flatten() {
            port.id = port.id.wrapping_sub(1);
            port.params.set_modified();
            port.props.set_modified();
        }

        Ok(port)
    }

    /// Get a port.
    pub fn get(&self, direction: Direction, id: PortId) -> Result<&Port> {
        let ports = self.get_direction(direction)?;

        let Some(port) = ports.get(id.index()) else {
            bail!("Port {id} not found in {direction:?} ports");
        };

        Ok(port)
    }

    /// Get a port mutably.
    pub fn get_mut(&mut self, direction: Direction, id: PortId) -> Result<&mut Port> {
        let ports = get_direction_mut!(self, direction)?;

        let Some(port) = ports.get_mut(id.index()) else {
            bail!("Port {id} not found in {direction:?} ports");
        };

        Ok(port)
    }

    #[inline]
    fn get_direction(&self, dir: Direction) -> Result<&Vec<Port>> {
        match dir {
            Direction::INPUT => Ok(&self.input_ports),
            Direction::OUTPUT => Ok(&self.output_ports),
            dir => panic!("Unknown port direction: {dir:?}"),
        }
    }
}

macro_rules! slice_iter {
    ($name:ident<$lt:lifetime>, $item:ty) => {
        impl<$lt> Iterator for $name<$lt> {
            type Item = &$lt $item;

            #[inline]
            fn next(&mut self) -> Option<Self::Item> {
                self.iter.next()
            }

            #[inline]
            fn nth(&mut self, n: usize) -> Option<Self::Item> {
                self.iter.nth(n)
            }

            #[inline]
            fn size_hint(&self) -> (usize, Option<usize>) {
                self.iter.size_hint()
            }
        }

        impl<$lt> DoubleEndedIterator for $name<$lt> {
            #[inline]
            fn next_back(&mut self) -> Option<Self::Item> {
                self.iter.next_back()
            }

            #[inline]
            fn nth_back(&mut self, n: usize) -> Option<Self::Item> {
                self.iter.nth_back(n)
            }
        }

        impl<$lt> ExactSizeIterator for $name<$lt> {
        }
    };
}

/// Iterator over output ports.
///
/// See [`Ports::output_ports()`].
pub struct InputPorts<'a> {
    iter: slice::Iter<'a, Port>,
}

slice_iter!(InputPorts<'a>, Port);

/// Iterator over input ports.
///
/// See [`Ports::input_ports()`].
pub struct OutputPorts<'a> {
    iter: std::slice::Iter<'a, Port>,
}

slice_iter!(OutputPorts<'a>, Port);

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
