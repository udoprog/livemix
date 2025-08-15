use core::fmt;
use core::marker::PhantomData;
use core::mem;
use core::ptr::NonNull;

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::VecDeque;
use std::collections::btree_map::Entry;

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

/// The identifier of a port.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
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
    pub fn new(direction: Direction) -> Self {
        Self {
            buffers: Vec::new(),
        }
    }
}

impl PortBuffers {
    /// Get the next input buffer.
    pub fn next_input<'io>(&self, mix: &'io mut PortMix) -> Option<PortInputBuffer<'io, '_>> {
        let status = unsafe { volatile!(mix.region, status).read() };

        if !(status & Status::HAVE_DATA) {
            return None;
        }

        let id = unsafe { volatile!(mix.region, buffer_id).read() };
        let buffer = self.get(mix.mix_id, id as u32)?;
        Some(PortInputBuffer { mix, buffer })
    }

    /// Just get the specified buffer by id.
    pub(crate) fn get(&self, mix_id: MixId, buffer_id: u32) -> Option<&Buffer> {
        let index = usize::try_from(buffer_id).ok()?;
        let b = self.buffers.iter().find(|b| b.mix_id == mix_id)?;
        b.buffers.get(index)
    }

    /// The given mix id has been removed, so clear any reservations that are present on it.
    pub(crate) fn free_all(&mut self, mix_id: MixId) {
        for buf in &mut self.buffers {
            for b in &mut buf.buffers {
                b.mixes.clear_bit(mix_id.into_u32());
            }
        }
    }

    /// Free the given buffer by id.
    fn free_output(&mut self, mix_id: MixId, buffer_id: u32) {
        let Some(buf) = self.buffers.first_mut() else {
            return;
        };

        debug_assert_eq!(buf.mix_id, MixId::INVALID);

        if let Some(buf) = buf.buffers.get_mut(buffer_id as usize) {
            buf.mixes.clear_bit(mix_id.into_u32());
        }
    }

    /// Get the next free buffer in the set.
    pub fn next_output<'mix>(
        &mut self,
        mixes: &'mix mut PortMixes,
    ) -> Option<PortOutputBuffer<'mix, '_>> {
        // Recycle buffers before we try and acquire a new one.
        for buf in &mut mixes.buffers {
            let status = unsafe { volatile!(buf.region, status).read() };
            let target_id = unsafe { volatile!(buf.region, buffer_id).read() };

            if status & Status::NEED_DATA && target_id >= 0 {
                self.free_output(buf.mix_id, target_id as u32);
            }
        }

        let buf = self.buffers.first_mut()?;
        debug_assert_eq!(buf.mix_id, MixId::INVALID);

        let buf = 'buf: {
            for buf in &mut buf.buffers {
                if buf.mixes == 0 {
                    for mix in &mixes.buffers {
                        buf.mixes.set_bit(mix.mix_id.into_u32())
                    }

                    break 'buf buf;
                }
            }

            return None;
        };

        let b = NonNull::from(buf);
        let port_buffers = NonNull::from(self);

        Some(PortOutputBuffer {
            io: mixes,
            port_buffers,
            buf: b,
            _marker: PhantomData,
        })
    }
}

/// An allocated input buffer.
#[must_use = "In order for the input buffer to be used again, `need_data` must be called"]
pub struct PortInputBuffer<'io, 'buf> {
    /// The IO buffers for the port.
    mix: &'io mut PortMix,
    /// The buffer that is being read.
    buffer: &'buf Buffer,
}

impl PortInputBuffer<'_, '_> {
    /// Access the underlying buffer mutably.
    pub fn buffer(&self) -> &Buffer {
        self.buffer
    }

    /// The mix the input buffer is associated with.
    pub fn mix_id(&self) -> MixId {
        self.mix.mix_id
    }

    /// Mark the input buffer as needing more data.
    pub fn need_data(self) -> Result<()> {
        unsafe { volatile!(self.mix.region, status).replace(flags::Status::NEED_DATA) };
        Ok(())
    }
}

/// An output buffer related to a port.
#[must_use = "In order for the output buffer to be used, `have_data` must be called"]
pub struct PortOutputBuffer<'io, 'buf> {
    io: &'io mut PortMixes,
    port_buffers: NonNull<PortBuffers>,
    pub buf: NonNull<Buffer>,
    _marker: PhantomData<&'buf mut PortBuffers>,
}

impl PortOutputBuffer<'_, '_> {
    /// Access the underlying buffer.
    pub fn buffer_mut(&mut self) -> &mut Buffer {
        // SAFETY: Returning this mutable reference prevents calling `have_data`
        // which requires mixed access again.
        unsafe { self.buf.as_mut() }
    }

    /// Mark the output buffer as having data.
    pub fn have_data(mut self) -> Result<()> {
        let id = unsafe { self.buf.as_ref().id };
        let port_buffers = unsafe { self.port_buffers.as_mut() };

        // Recycle buffers.
        for buf in &mut self.io.buffers {
            let status = unsafe { volatile!(buf.region, status).read() };

            if !(status & Status::NEED_DATA) && !(status & Status::OK) {
                port_buffers.free_output(buf.mix_id, id);
                continue;
            }

            unsafe {
                volatile!(buf.region, buffer_id).replace(id as i32);
                volatile!(buf.region, status).replace(flags::Status::HAVE_DATA);
            };
        }

        Ok(())
    }
}

/// The IO area for a port.
///
/// This is keyed by mix, since it might refer to multiple links.
pub struct PortMix {
    /// The mix identifier.
    pub(crate) mix_id: MixId,
    /// The memory region.
    pub(crate) region: Region<ffi::IoBuffers>,
}

/// The IO buffers for a port.
#[derive(Default)]
pub struct PortMixes {
    pub buffers: Vec<PortMix>,
}

impl PortMixes {
    /// Iterate over port mixes.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut PortMix> {
        self.buffers.iter_mut()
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
    pub port_buffers: PortBuffers,
    /// The IO clock region for the port.
    pub io_clock: Option<Region<ffi::IoClock>>,
    /// The IO position region for the port.
    pub io_position: Option<Region<ffi::IoPosition>>,
    /// The IO buffers region for the port.
    pub mixes: PortMixes,
    /// The mix information for the port.
    ///
    /// This tells you the peers are connected to the port.
    pub mix_info: PortMixInfo,
    pub props: Properties,
    pub params: Parameters,
}

impl Port {
    fn new(direction: Direction, id: PortId) -> Self {
        Self {
            direction,
            id,
            port_buffers: PortBuffers::new(direction),
            io_clock: None,
            io_position: None,
            mixes: PortMixes::default(),
            props: Properties::new(),
            params: Parameters::new(),
            mix_info: PortMixInfo::default(),
        }
    }

    /// Take the modified state of the port.
    #[inline]
    pub(crate) fn is_modified(&mut self) -> bool {
        self.props.is_modified() || self.params.is_modified()
    }

    /// Replace the current set of buffers for this port.
    #[inline]
    #[tracing::instrument(skip(self, f, buffers), fields(port_id = ?self.id, mix_id = ?buffers.mix_id), ret(level = Level::TRACE))]
    pub(crate) fn replace_buffers(&mut self, mut buffers: Buffers, mut f: impl FnMut(Buffers)) {
        // Fox INVALID mix id, the provided buffer applies to all mixes.
        if buffers.mix_id == MixId::INVALID {
            for buf in self.port_buffers.buffers.drain(..) {
                f(buf);
            }

            self.port_buffers.buffers.push(buffers);
        } else {
            for buf in self
                .port_buffers
                .buffers
                .extract_if(.., |b| b.mix_id == buffers.mix_id)
            {
                f(buf);
            }

            self.port_buffers.buffers.push(buffers);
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
    output_ports: Vec<Port>,
    last_input_len: usize,
    last_output_len: usize,
}

impl Ports {
    /// Construct a new collection of ports.
    #[inline]
    pub(crate) fn new() -> Self {
        Self {
            input_ports: Vec::new(),
            output_ports: Vec::new(),
            last_input_len: 0,
            last_output_len: 0,
        }
    }

    /// Resize the input ports.
    ///
    /// Any ports which exist and fall outside of the specified range will be
    /// removed.
    #[inline]
    pub fn resize_inputs<E>(
        &mut self,
        len: usize,
        mut resize_with: impl FnMut(&mut Port) -> Result<(), E> + Copy,
    ) -> Result<(), E> {
        if len < self.input_ports.len() {
            self.input_ports.truncate(len);
        } else {
            for n in self.input_ports.len()..len {
                let mut port = Port::new(Direction::INPUT, PortId::new(n as u32));
                resize_with(&mut port)?;
                self.input_ports.push(port);
            }
        }

        self.last_input_len = self.last_input_len.max(len);
        Ok(())
    }

    /// Resize the output ports.
    ///
    /// Any ports which exist and fall outside of the specified range will be
    /// removed.
    #[inline]
    pub fn resize_outputs<E>(
        &mut self,
        len: usize,
        mut resize_with: impl FnMut(&mut Port) -> Result<(), E> + Copy,
    ) -> Result<(), E> {
        if len < self.output_ports.len() {
            self.output_ports.truncate(len);
        } else {
            for n in self.output_ports.len()..len {
                let mut port = Port::new(Direction::OUTPUT, PortId::new(n as u32));
                resize_with(&mut port)?;
                self.output_ports.push(port);
            }
        }

        self.last_output_len = self.last_output_len.max(len);
        Ok(())
    }

    /// Iterate over input ports that should be removed.
    #[inline]
    pub fn removed(&mut self) -> impl Iterator<Item = (Direction, PortId)> {
        let last = mem::replace(&mut self.last_input_len, self.input_ports.len());
        let a = (self.input_ports.len()..last).map(|id| (Direction::INPUT, PortId::new(id as u32)));

        let last = mem::replace(&mut self.last_output_len, self.output_ports.len());
        let b =
            (self.output_ports.len()..last).map(|id| (Direction::OUTPUT, PortId::new(id as u32)));
        a.chain(b)
    }

    /// Access input ports.
    #[inline]
    pub fn inputs(&self) -> &[Port] {
        &self.input_ports
    }

    /// Access input ports mutably.
    #[inline]
    pub fn inputs_mut(&mut self) -> &mut [Port] {
        &mut self.input_ports
    }

    /// Access output ports.
    #[inline]
    pub fn outputs(&self) -> &[Port] {
        &self.output_ports
    }

    /// Access output ports mutably.
    #[inline]
    pub fn outputs_mut(&mut self) -> &mut [Port] {
        &mut self.output_ports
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
