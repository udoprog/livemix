use core::cell::Cell;
use core::mem::MaybeUninit;

use alloc::vec::Vec;

use protocol::ffi;
use protocol::flags;
use protocol::id;

use crate::MixId;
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
    pub(crate) region: Region<[MaybeUninit<u8>]>,
    pub flags: flags::DataFlag,
    pub chunk: Region<ffi::Chunk>,
}

impl Data {
    /// Read the valid region of the data according to the associated chunk.
    ///
    /// # Safety
    ///
    /// The chunk must be readable and the data storage live. The caller must
    /// hold the PipeWire buffer for reading, with its published bytes initialized
    /// and no concurrent writer until all derived reads finish.
    pub unsafe fn valid_region(&self) -> Option<Region<[u8]>> {
        unsafe {
            if self.region.is_empty() {
                return None;
            }
            let chunk = self.chunk.read();
            let offset = chunk.offset as usize % self.region.len();
            let size = (chunk.size as usize).min(self.region.len() - offset);
            Some(self.region.slice(offset, size)?.cast_array_unchecked())
        }
    }

    /// Return the uninitialized region of the data.
    pub fn uninit_region(&self) -> Region<[MaybeUninit<u8>]> {
        self.region.clone()
    }

    /// Write a complete chunk to the data region.
    pub fn write_chunk(&self, chunk: ffi::Chunk) {
        // SAFETY: We assume the chunk region is valid through construction.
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

    /// Check if the buffer is free.
    #[inline]
    pub(crate) fn is_free(&self) -> bool {
        // If the mixes bit set is 0, then the buffer is free.
        self.mixes.get() == 0
    }

    /// The bit in [`Buffer::mixes`] tracking the given mix.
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
    pub mix_id: MixId,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_region_bounds_peer_chunks() {
        let mut storage = [MaybeUninit::new(42u8); 8];
        let mut chunks = [ffi::Chunk {
            offset: 0,
            size: 0,
            stride: 1,
            flags: flags::ChunkFlags::NONE,
        }];
        let region = unsafe { Region::from_slice(0, &mut storage) };
        let chunk = unsafe { Region::from_slice(0, &mut chunks) }
            .cast()
            .unwrap();
        let mut data = Data {
            region,
            flags: flags::DataFlag::NONE,
            chunk,
        };
        for (offset, size, expected_offset, expected_size) in [
            (0, 8, 0, 8),
            (3, 2, 3, 2),
            (3, 8, 3, 5),
            (11, 2, 3, 2),
            (7, 0, 7, 0),
            (u32::MAX, u32::MAX, 7, 1),
        ] {
            data.write_chunk(ffi::Chunk {
                offset,
                size,
                stride: 1,
                flags: flags::ChunkFlags::NONE,
            });
            let valid = unsafe { data.valid_region() }.unwrap();
            assert_eq!(valid.len(), expected_size);
            assert_eq!(
                valid.as_ptr(),
                data.region
                    .as_ptr()
                    .cast::<u8>()
                    .wrapping_add(expected_offset)
            );
            assert!(unsafe { valid.as_slice() }.iter().all(|&byte| byte == 42));
        }
        data.region = data.region.slice(0, 0).unwrap();
        assert!(unsafe { data.valid_region() }.is_none());
    }
}
