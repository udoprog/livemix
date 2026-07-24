//! Unsafe utilities for working with pointers to data structures.

use core::ptr::NonNull;
use core::sync::atomic::{AtomicI32, AtomicU32, Ordering};

use protocol::{consts, flags};

mod sealed_atomic_ops {
    use core::sync::atomic::{AtomicI32, AtomicU32, AtomicU64};

    pub trait Sealed {}
    impl Sealed for AtomicU32 {}
    impl Sealed for AtomicI32 {}
    impl Sealed for AtomicU64 {}
}

/// A trait for atomic operations on types.
pub trait AtomicOps<T>
where
    Self: self::sealed_atomic_ops::Sealed,
{
    fn store(&self, value: T);

    fn swap(&self, value: T) -> T;

    fn load(&self) -> T;

    fn compare_exchange(&self, current: T, new: T) -> bool;

    fn fetch_sub(&self, value: T) -> T;
}

macro_rules! atomic {
    ($($atomic:ident, $repr:ty),* $(,)?) => {
        $(impl AtomicOps<$repr> for $atomic {
            #[inline]
            fn store(&self, value: $repr) {
                $atomic::store(self, value, Ordering::SeqCst);
            }

            #[inline]
            fn swap(&self, value: $repr) -> $repr {
                $atomic::swap(self, value, Ordering::SeqCst)
            }

            #[inline]
            fn load(&self) -> $repr {
                $atomic::load(self, Ordering::SeqCst)
            }

            #[inline]
            fn compare_exchange(&self, current: $repr, new: $repr) -> bool {
                $atomic::compare_exchange(self, current, new, Ordering::SeqCst, Ordering::SeqCst).is_ok()
            }

            #[inline]
            fn fetch_sub(&self, value: $repr) -> $repr {
                $atomic::fetch_sub(self, value, Ordering::SeqCst)
            }
        })*
    };
}

atomic! {
    AtomicU32, u32,
    AtomicI32, i32,
}

mod sealed_into_atomic {
    use protocol::consts;
    use protocol::flags;

    pub trait Sealed {}
    impl Sealed for consts::Activation {}
    impl Sealed for flags::Status {}
    impl Sealed for u32 {}
    impl Sealed for i32 {}
    impl Sealed for u64 {}
}

/// Helper trait to convert values into ones compatible with atomic operations.
pub trait IntoAtomic
where
    Self: self::sealed_into_atomic::Sealed,
{
    type Repr;
    type Atomic: AtomicOps<Self::Repr>;

    fn into_repr(self) -> Self::Repr;

    fn from_repr(repr: Self::Repr) -> Self;
}

impl IntoAtomic for consts::Activation {
    type Repr = u32;
    type Atomic = AtomicU32;

    #[inline]
    fn into_repr(self) -> Self::Repr {
        self.into_raw()
    }

    #[inline]
    fn from_repr(repr: Self::Repr) -> Self {
        Self::from_raw(repr)
    }
}

impl IntoAtomic for flags::Status {
    type Repr = i32;
    type Atomic = AtomicI32;

    #[inline]
    fn into_repr(self) -> Self::Repr {
        self.into_raw()
    }

    #[inline]
    fn from_repr(repr: Self::Repr) -> Self {
        Self::from_raw(repr)
    }
}

impl IntoAtomic for u32 {
    type Repr = u32;
    type Atomic = AtomicU32;

    #[inline]
    fn into_repr(self) -> Self::Repr {
        self
    }

    #[inline]
    fn from_repr(repr: Self::Repr) -> Self {
        repr
    }
}

impl IntoAtomic for i32 {
    type Repr = i32;
    type Atomic = AtomicI32;

    #[inline]
    fn into_repr(self) -> Self::Repr {
        self
    }

    #[inline]
    fn from_repr(repr: Self::Repr) -> Self {
        repr
    }
}

/// A pointer to an atomic field.
///
/// This is constructed using the [`atomic!`] macro and wraps a memory location
/// that supports atomic operations. Since Rust has no insight into the memory
/// being accessed, all access is `unsafe`.
///
/// # Safety
///
/// The caller is responsible for ensuring that the memory being accessed is
/// valid.
#[repr(transparent)]
pub struct Atomic<T>
where
    T: IntoAtomic,
{
    ptr: NonNull<T::Atomic>,
}

impl<T> Atomic<T>
where
    T: IntoAtomic,
{
    /// Create a new `Atomic` pointer from a raw pointer.
    ///
    /// # Safety
    ///
    /// The pointer must point to a validly inhabited value of type `T`.
    #[inline]
    pub unsafe fn new_unchecked(ptr: *const T) -> Self {
        debug_assert!(!ptr.is_null(), "Atomic pointer cannot be null");
        debug_assert!(
            ptr.align_offset(align_of::<T>()) == 0,
            "Atomic pointer must be aligned"
        );

        Self {
            ptr: unsafe { NonNull::new_unchecked(ptr.cast_mut().cast()) },
        }
    }

    #[inline]
    pub fn store(&self, value: T) {
        // SAFETY: We are assuming that the pointer is valid and aligned.
        unsafe { (*self.ptr.as_ptr()).store(T::into_repr(value)) }
    }

    #[inline]
    pub fn swap(&self, value: T) -> T {
        // SAFETY: We are assuming that the pointer is valid and aligned.
        unsafe { T::from_repr((*self.ptr.as_ptr()).swap(T::into_repr(value))) }
    }

    #[inline]
    pub fn fetch_sub(&self, value: T) -> T {
        // SAFETY: We are assuming that the pointer is valid and aligned.
        unsafe { T::from_repr((*self.ptr.as_ptr()).fetch_sub(T::into_repr(value))) }
    }

    #[inline]
    pub fn load(&self) -> T {
        // SAFETY: We are assuming that the pointer is valid and aligned.
        unsafe { T::from_repr((*self.ptr.as_ptr()).load()) }
    }

    #[inline]
    pub fn compare_exchange(&self, current: T, new: T) -> bool {
        // SAFETY: We are assuming that the pointer is valid and aligned.
        unsafe { (*self.ptr.as_ptr()).compare_exchange(T::into_repr(current), T::into_repr(new)) }
    }
}

/// A field that can be volatilely read or written to.
///
/// This is a best effort wrapper around a pointer to try and avoid having the
/// compiler make assumptions about the memory being accessed, particularly how
/// it's being cached. Since Rust has no insight into the memory being accessed,
/// all access is `unsafe`.
///
/// # Safety
///
/// The caller is responsible for ensuring that the memory being accessed is
/// valid.
#[repr(transparent)]
pub struct Volatile<T> {
    ptr: NonNull<T>,
}

impl<T> Volatile<T> {
    /// Create a new `Volatile` pointer from a raw pointer.
    ///
    /// # Safety
    ///
    /// The pointer must point to a validly initialized value of type `T`.
    #[inline]
    pub unsafe fn new_unchecked(ptr: *const T) -> Self {
        debug_assert!(!ptr.is_null(), "Volatile pointer cannot be null");
        debug_assert!(
            ptr.align_offset(align_of::<T>()) == 0,
            "Volatile pointer must be aligned"
        );

        Self {
            ptr: unsafe { NonNull::new_unchecked(ptr.cast_mut()) },
        }
    }

    /// Read the value.
    ///
    /// # Safety
    ///
    /// The caller is responsible for ensuring that the data being pointed to is
    /// a validly initialized value of type `T`.
    pub fn read(&self) -> T
    where
        T: Copy,
    {
        // SAFETY: We are assuming that the field pointer is valid.
        unsafe { self.ptr.as_ptr().read_volatile() }
    }

    /// Write a value.
    ///
    /// # Safety
    ///
    /// The caller is responsible for ensuring that the data being pointed to is
    /// aligned and sized for the type `T`.
    pub fn write(&self, value: T)
    where
        T: Copy,
    {
        // SAFETY: We are assuming that the field pointer is valid.
        unsafe { self.ptr.as_ptr().write_volatile(value) };
    }

    /// Replace a value and return the old one.
    pub fn replace(&self, value: T) -> T
    where
        T: Copy,
    {
        // SAFETY: We are assuming that the field pointer is valid.
        unsafe {
            let old = self.ptr.as_ptr().read_volatile();
            self.ptr.as_ptr().write_volatile(value);
            old
        }
    }
}

#[doc(hidden)]
#[macro_export]
macro_rules! __volatile {
    ($this:expr, $($tt:tt)*) => {
        $crate::ptr::Volatile::new_unchecked(core::ptr::addr_of!((*$this.as_ptr()).$($tt)*))
    };
}

pub use __volatile as volatile;

#[doc(hidden)]
#[macro_export]
macro_rules! __atomic {
    ($this:expr, $($tt:tt)*) => {
        // SAFETY: We assume that the pointer is valid and aligned.
        $crate::ptr::Atomic::new_unchecked(core::ptr::addr_of!((*$this.as_ptr()).$($tt)*))
    };
}

pub use __atomic as atomic;
