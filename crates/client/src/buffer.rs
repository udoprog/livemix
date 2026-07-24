use core::cell::Cell;
use core::mem::MaybeUninit;

use alloc::vec::Vec;

use bittle::BitsMut;
use bittle::BitsOwned;
use protocol::consts;
use protocol::consts::Direction;
use protocol::ffi;
use protocol::flags;
use protocol::id;

use crate::MixId;
use crate::PortId;
use crate::memory::Region;

#[derive(Debug)]
#[non_exhaustive]
pub struct Meta {
    pub ty: id::Meta,
    pub region: Region<[MaybeUninit<u8>]>,
}

#[derive(Debug)]
#[non_exhaustive]
pub struct Data {
    pub(crate) ty: id::DataType,
    pub(crate) region: Region<[MaybeUninit<u8>]>,
    pub flags: flags::DataFlag,
    pub chunk: Region<ffi::Chunk>,
}

impl Data {
    /// Read the valid region of the data according to the associated chunk.
    ///
    /// # Safety
    ///
    /// The caller must ensure that the region is valid.
    pub unsafe fn valid_region(&self) -> Option<Region<[u8]>> {
        unsafe {
            let chunk = self.chunk.as_ref();
            let offset = chunk.offset as usize % self.region.len();
            let size = (chunk.size as usize - offset).min(self.region.len());
            Some(self.region.slice(offset, size)?.cast_array_unchecked())
        }
    }

    /// Return the uninitialized region of the data.
    pub fn uninit_region(&self) -> Region<[MaybeUninit<u8>]> {
        self.region.clone()
    }

    /// Write a complete chunk to the data region.
    pub fn write_chunk(&self, chunk: ffi::Chunk) {
        /// SAFETY: We assume the chunk region is valid through construction.
        unsafe {
            self.chunk.write(chunk);
        }
    }
}

/// The number of distinct mixes a single buffer can be reserved against.
const MIX_BITS: usize = u128::BITS as usize;

#[derive(Debug)]
#[non_exhaustive]
pub struct Buffer {
    pub(crate) id: u32,
    pub metas: Vec<Meta>,
    pub datas: Vec<Data>,
    /// Internal bit set indicating which mix is using this buffer.
    ///
    /// A value of `0` indicates that the buffer is available. This is only used
    /// for output buffers.
    mixes: Cell<u128>,
}

impl Buffer {
    #[inline]
    pub fn new(id: u32, metas: Vec<Meta>, datas: Vec<Data>) -> Self {
        Self {
            id,
            metas,
            datas,
            mixes: Cell::new(0),
        }
    }

    /// Iterate over available mixes.
    pub(crate) fn mixes(&self) -> impl Iterator<Item = MixId> + '_ {
        self.mixes.get().into_iter_ones().map(MixId::new)
    }

    /// Check if the buffer is free.
    #[inline]
    pub(crate) fn is_free(&self) -> bool {
        // If the mixes bit set is 0, then the buffer is free.
        self.mixes.get() == 0
    }

    /// The bit in [`Buffer::mixes`] tracking the given mix.
    ///
    /// Mix ids are assigned per port and recycled as links come and go, so in
    /// practice they stay well below [`MIX_BITS`]. Ids beyond that -- including
    /// [`MixId::INVALID`] -- fold onto the last bit rather than shifting out of
    /// range, which would panic in a debug build. Sharing a bit is safe in the
    /// direction that matters: it can only keep a buffer reserved for longer
    /// than necessary, never hand it out while a peer still holds it.
    #[inline]
    fn mix_bit(mix_id: MixId) -> u128 {
        1 << (mix_id.into_u32() as usize).min(MIX_BITS - 1)
    }

    /// Insert mixes that are used by this buffer.
    #[inline]
    pub(crate) fn insert_mixes(&self, mixes: impl IntoIterator<Item = MixId>) {
        let mut value = self.mixes.get();

        for mix_id in mixes {
            value |= Self::mix_bit(mix_id);
        }

        self.mixes.set(value);
    }

    /// Indicate that the buffer is no longer used by the given mix.
    #[inline]
    pub(crate) fn clear_mix(&self, mix_id: MixId) {
        let value = self.mixes.get() & !Self::mix_bit(mix_id);
        self.mixes.set(value);
    }
}

#[derive(Debug)]
#[non_exhaustive]
pub struct Buffers {
    pub direction: Direction,
    pub port_id: PortId,
    pub mix_id: MixId,
    pub flags: u32,
    pub buffers: Vec<Buffer>,
}

impl Buffers {
    /// Free the given buffer by id.
    pub(crate) fn free_output(&self, mix_id: MixId, buffer_id: u32) {
        debug_assert_eq!(self.mix_id, MixId::INVALID);

        if let Some(buf) = self.buffers.get(buffer_id as usize) {
            buf.clear_mix(mix_id);
        }
    }
}
