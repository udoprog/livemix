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
    // The zero test comes *first*, and that is the whole point of the order: a
    // child size is read off the wire, `size % 0` panics, and the guard used to
    // sit after the very expression it was guarding — so a malformed array
    // header announcing a zero-sized child took the process down rather than
    // being refused.
    if child_size == 0 || !size.is_multiple_of(child_size) {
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

#[cfg(test)]
mod tests {
    use super::array_remaining;

    /// A child size of zero arrives from an array header, which is to say from
    /// the wire. It has to be refused rather than divided by.
    #[test]
    fn a_zero_child_size_is_refused_rather_than_dividing_by_it() {
        assert!(array_remaining(16, 0).is_err());
        // Zero of them, which is the case a bare `is_multiple_of` answers
        // `true` for.
        assert!(array_remaining(0, 0).is_err());
    }

    #[test]
    fn a_size_which_is_not_whole_children_is_refused() {
        assert!(array_remaining(9, 4).is_err());
        assert_eq!(array_remaining(8, 4).ok(), Some(2));
        assert_eq!(array_remaining(0, 4).ok(), Some(0));
    }
}
