#[cfg(feature = "alloc")]
use core::slice;

#[cfg(feature = "alloc")]
use crate::Slice;
#[cfg(feature = "alloc")]
use alloc::vec::Vec;

mod sealed {
    #[cfg(feature = "alloc")]
    use alloc::vec::Vec;

    #[cfg(feature = "alloc")]
    use crate::DynamicBuf;
    use crate::{ArrayBuf, Slice, TakeSlice};

    pub trait Sealed {}

    impl<const N: usize> Sealed for ArrayBuf<N> {}
    impl Sealed for DynamicBuf {}
    impl Sealed for Vec<u8> {}
    impl Sealed for Slice<'_> {}
    impl<R> Sealed for &mut R where R: ?Sized + TakeSlice {}
}

/// Base trait to convert something into a reader which borrows from `&self`.
pub trait TakeSlice
where
    Self: self::sealed::Sealed,
{
    /// Take the interior value of the container as a slice, effectively
    /// emptying the container.
    fn take_slice(&mut self) -> Slice<'_>;
}

#[cfg(feature = "alloc")]
impl TakeSlice for Vec<u8> {
    #[inline]
    fn take_slice(&mut self) -> Slice<'_> {
        // We are handing off the interior slice, to prevent it from being taken
        // again we mark the vector as empty.
        unsafe {
            let ptr = self.as_ptr();
            let len = self.len();
            self.set_len(0);
            Slice::new(slice::from_raw_parts(ptr, len))
        }
    }
}

impl<R> TakeSlice for &mut R
where
    R: ?Sized + TakeSlice,
{
    #[inline]
    fn take_slice(&mut self) -> Slice<'_> {
        (**self).take_slice()
    }
}
