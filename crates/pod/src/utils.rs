//! Utilities for working with aligned types and buffers.

use crate::{Error, ErrorKind, SizeOverflow, WordOverflow};

#[repr(align(8))]
pub(crate) struct WordBytes([u8; 8]);

impl WordBytes {
    pub(crate) fn new() -> Self {
        // SAFETY: This just constructs an array of uninitialized values.
        Self([0; 8])
    }

    /// Write a `usize` value to the lower end of the region.
    #[inline]
    pub(crate) fn write_usize(&mut self, value: usize) {
        // SAFETY: 8-byte alignment ensures that the pointer is valid for
        // writing.
        unsafe {
            self.0.as_mut_ptr().cast::<usize>().write(value);
        }
    }

    /// Reading a `usize` value from the lower end of the region..
    #[inline]
    pub(crate) fn read_usize(&self) -> usize {
        // SAFETY: 8-byte alignment ensures that the pointer is valid for
        // reading.
        unsafe { self.0.as_ptr().cast::<usize>().read() }
    }

    /// Write literal half-words to the entirety for the region.
    #[inline]
    pub(crate) fn write_half_words(&mut self, value: [u32; 2]) {
        // SAFETY: The region is valid for writing.
        unsafe {
            self.0.as_mut_ptr().cast::<[u32; 2]>().write(value);
        }
    }

    #[inline]
    pub(crate) fn as_array(&self) -> &[u64; 1] {
        // SAFETY: Type is always initialized to something valid.
        unsafe { &*self.0.as_ptr().cast::<[u64; 1]>() }
    }
}

pub(crate) fn array_remaining(size: usize, child_size: usize) -> Result<usize, Error> {
    if size % child_size != 0 || child_size == 0 {
        return Err(Error::new(ErrorKind::ArraySizeMismatch {
            size,
            child_size,
        }));
    }

    Ok(size / child_size)
}

#[inline(always)]
pub(crate) fn to_word(size: usize) -> Result<u32, WordOverflow> {
    u32::try_from(size).map_err(|_| WordOverflow { size })
}

#[inline(always)]
pub(crate) fn to_size(size: u32) -> Result<usize, SizeOverflow> {
    usize::try_from(size).map_err(|_| SizeOverflow { size })
}
