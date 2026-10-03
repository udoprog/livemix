#![no_std]

#[cfg(feature = "alloc")]
extern crate alloc;

#[cfg(feature = "std")]
extern crate std;

use core::mem::{self, MaybeUninit};
use core::slice;

/// Indicates a type which has all bit patterns inhabited.
///
/// # Safety
///
/// This is unsafe to implement since it requires information about the type, in
/// particular that all bit patterns are inhabitable.
pub unsafe trait BytesInhabited
where
    Self: 'static + Copy,
{
}

unsafe impl<T: Copy + 'static> BytesInhabited for MaybeUninit<T> {}
unsafe impl BytesInhabited for f32 {}
unsafe impl BytesInhabited for f64 {}
unsafe impl BytesInhabited for u8 {}
unsafe impl BytesInhabited for i8 {}
unsafe impl BytesInhabited for u16 {}
unsafe impl BytesInhabited for i16 {}
unsafe impl BytesInhabited for i32 {}
unsafe impl BytesInhabited for u32 {}
unsafe impl BytesInhabited for i64 {}
unsafe impl BytesInhabited for u64 {}
unsafe impl<T, const N: usize> BytesInhabited for [T; N] where T: BytesInhabited {}

/// Helper type which alllows for building buffers of type `U` which are aligned
/// to type `T` of size `N`.
#[repr(C, align(8))]
pub struct UninitAlign<T>(MaybeUninit<T>);

impl<T> UninitAlign<T>
where
    T: Copy,
{
    /// Get a mutable slice of the aligned value.
    #[inline]
    pub fn as_mut_slice(&mut self) -> &mut [MaybeUninit<u8>] {
        unsafe { slice::from_raw_parts_mut(self.as_mut_ptr(), self.size()) }
    }

    /// Get a pointer to the word representation of the value.
    #[inline]
    pub fn as_mut_ptr(&mut self) -> *mut MaybeUninit<u8> {
        (&mut self.0 as *mut MaybeUninit<T>).cast()
    }

    /// Get the size of the region in word.
    #[inline]
    pub fn size(&self) -> usize {
        mem::size_of::<T>()
    }
}

impl<T> UninitAlign<T> {
    /// Construct a new uninitialized value.
    #[inline]
    pub const fn uninit() -> Self {
        // SAFETY: This just constructs an array of uninitialized values.
        Self(MaybeUninit::uninit())
    }

    /// Assume that the value is initialized and return it.
    ///
    /// # Safety
    ///
    /// The value must have been initialized before calling this method.
    #[inline]
    pub unsafe fn assume_init(self) -> T {
        // Assume that the value is initialized.
        unsafe { self.0.assume_init() }
    }
}
