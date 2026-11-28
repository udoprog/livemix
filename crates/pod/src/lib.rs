//! [<img alt="github" src="https://img.shields.io/badge/github-udoprog/livemix-8da0cb?style=for-the-badge&logo=github" height="20">](https://github.com/udoprog/livemix)
//! [<img alt="crates.io" src="https://img.shields.io/crates/v/pod.svg?style=for-the-badge&color=fc8d62&logo=rust" height="20">](https://crates.io/crates/pod)
//! [<img alt="docs.rs" src="https://img.shields.io/badge/docs.rs-pod-66c2a5?style=for-the-badge&logoColor=white&logo=data:image/svg+xml;base64,PHN2ZyByb2xlPSJpbWciIHhtbG5zPSJodHRwOi8vd3d3LnczLm9yZy8yMDAwL3N2ZyIgdmlld0JveD0iMCAwIDUxMiA1MTIiPjxwYXRoIGZpbGw9IiNmNWY1ZjUiIGQ9Ik00ODguNiAyNTAuMkwzOTIgMjE0VjEwNS41YzAtMTUtOS4zLTI4LjQtMjMuNC0zMy43bC0xMDAtMzcuNWMtOC4xLTMuMS0xNy4xLTMuMS0yNS4zIDBsLTEwMCAzNy41Yy0xNC4xIDUuMy0yMy40IDE4LjctMjMuNCAzMy43VjIxNGwtOTYuNiAzNi4yQzkuMyAyNTUuNSAwIDI2OC45IDAgMjgzLjlWMzk0YzAgMTMuNiA3LjcgMjYuMSAxOS45IDMyLjJsMTAwIDUwYzEwLjEgNS4xIDIyLjEgNS4xIDMyLjIgMGwxMDMuOS01MiAxMDMuOSA1MmMxMC4xIDUuMSAyMi4xIDUuMSAzMi4yIDBsMTAwLTUwYzEyLjItNi4xIDE5LjktMTguNiAxOS45LTMyLjJWMjgzLjljMC0xNS05LjMtMjguNC0yMy40LTMzLjd6TTM1OCAyMTQuOGwtODUgMzEuOXYtNjguMmw4NS0zN3Y3My4zek0xNTQgMTA0LjFsMTAyLTM4LjIgMTAyIDM4LjJ2LjZsLTEwMiA0MS40LTEwMi00MS40di0uNnptODQgMjkxLjFsLTg1IDQyLjV2LTc5LjFsODUtMzguOHY3NS40em0wLTExMmwtMTAyIDQxLjQtMTAyLTQxLjR2LS42bDEwMi0zOC4yIDEwMiAzOC4ydi42em0yNDAgMTEybC04NSA0Mi41di03OS4xbDg1LTM4Ljh2NzUuNHptMC0xMTJsLTEwMiA0MS40LTEwMi00MS40di0uNmwxMDItMzguMiAxMDIgMzguMnYuNnoiPjwvcGF0aD48L3N2Zz4K" height="20">](https://docs.rs/pod)
//! [<img alt="manual" src="https://img.shields.io/badge/manual-livemix-e8590c?style=for-the-badge&logo=mdbook&logoColor=white" height="20">](https://udoprog.github.io/livemix/#/manual/)
//!
//! Pure Rust, `no_std`-compatible implementation of PipeWire's
//! [SPA POD](https://docs.pipewire.org/page_spa_pod.html) (Plain Old Data)
//! binary serialization format.
//!
//! POD is the typed, 8-byte-aligned wire representation used throughout the
//! [PipeWire native protocol](https://docs.pipewire.org/page_native_protocol.html)
//! for parameters, events, properties, and structured messages.
//!
//! <br>
//!
//! ## Features
//!
//! * **No-std friendly**: works with fixed stack buffers via [`array()`]
//!   ([`ArrayBuf`]) or borrowed slices via [`slice()`] ([`Slice`]); enable the
//!   `alloc` feature for heap-backed [`dynamic()`] ([`DynamicBuf`]) buffers.
//! * **Typed encoding & decoding**: implement or derive [`Readable`] and
//!   [`Writable`] for structs and SPA objects (see [`__derives`] for attribute
//!   documentation).
//! * **Structured builders & readers**: build and inspect POD primitives,
//!   [`Struct`], [`Object`], [`Array`], [`Choice`], [`Sequence`], and dynamic
//!   [`Value`]s without intermediate allocations.
//!
//! <br>
//!
//! ## Examples
//!
//! ```
//! use pod::{Readable, Writable};
//!
//! #[derive(Debug, PartialEq, Readable, Writable)]
//! struct Sample<'de> {
//!     channels: u32,
//!     label: &'de str,
//! }
//!
//! let mut buf = pod::array();
//! buf.as_mut().write(Sample {
//!     channels: 2,
//!     label: "stereo",
//! })?;
//!
//! let decoded = buf.as_ref().read::<Sample>()?;
//! assert_eq!(
//!     decoded,
//!     Sample {
//!         channels: 2,
//!         label: "stereo",
//!     }
//! );
//! # Ok::<_, pod::Error>(())
//! ```

#![no_std]
#![allow(clippy::should_implement_trait)]
#![allow(clippy::module_inception)]

#[cfg(feature = "alloc")]
extern crate alloc;

#[cfg(feature = "std")]
extern crate std;

pub(crate) const PADDING: usize = core::mem::size_of::<u64>();

#[cfg(all(test, feature = "alloc"))]
mod tests;

pub mod __derives;
pub mod macros;

pub(crate) mod bstr;

mod into_raw;
#[doc(inline)]
pub use self::into_raw::IntoRaw;

mod pod;
#[doc(inline)]
pub use self::pod::Pod;

mod value;
pub use self::value::Value;

mod pod_kind;
pub use self::pod_kind::{
    BuildPod, ChildPod, ControlPod, PackedPod, PaddedPod, PropertyPod, ReadPod,
};

pub(crate) mod ty;
pub use self::ty::Type;

pub mod utils;

mod id;
pub use self::id::{Id, RawId};

mod writable;
#[doc(inline)]
pub use self::writable::Writable;
#[doc(inline)]
/// See [`__derives`] for documentation.
pub use pod_macros::Writable;

mod embeddable;
#[doc(inline)]
pub use self::embeddable::Embeddable;

mod readable;
#[doc(inline)]
pub use self::readable::Readable;
#[doc(inline)]
/// See [`__derives`] for documentation.
pub use pod_macros::Readable;

mod unsized_writable;
pub use self::unsized_writable::UnsizedWritable;

pub(crate) mod sized_writable;
pub use self::sized_writable::SizedWritable;

mod unsized_readable;
pub use self::unsized_readable::UnsizedReadable;

pub(crate) mod sized_readable;
pub use self::sized_readable::SizedReadable;

mod read;
pub use self::read::{Array, Choice, Object, Sequence, Struct};

pub mod buf;
#[cfg(feature = "alloc")]
#[doc(inline)]
pub use self::buf::DynamicBuf;
#[doc(inline)]
pub use self::buf::{ArrayBuf, Slice, WriterSlice};

mod writer;
pub use self::writer::Writer;

mod as_slice;
pub use self::as_slice::AsSlice;

mod take_slice;
pub use self::take_slice::TakeSlice;

mod reader;
pub use self::reader::Reader;

mod error;
pub use self::error::{BufferUnderflow, Error};
use self::error::{ErrorKind, SizeOverflow, WordOverflow};

mod rectangle;
pub use self::rectangle::Rectangle;

mod fraction;
pub use self::fraction::Fraction;

mod bitmap;
pub use self::bitmap::Bitmap;
#[cfg(feature = "alloc")]
pub use self::bitmap::OwnedBitmap;

mod property;
pub use self::property::Property;

mod control;
pub use self::control::Control;

mod pointer;
pub use self::pointer::Pointer;

mod fd;
pub use self::fd::Fd;

mod choice;
pub use self::choice::ChoiceType;

pub mod builder;
#[doc(inline)]
pub use self::builder::Builder;

mod pod_stream;
#[doc(inline)]
pub use self::pod_stream::{PodItem, PodStream};

mod pod_sink;
#[doc(inline)]
pub use self::pod_sink::PodSink;

/// Construct a new [`Pod`] with a 128 word-sized array buffer.
///
/// # Examples
///
/// ```
/// let mut pod = pod::array();
/// pod.as_mut().write(10i32)?;
/// assert_eq!(pod.as_ref().read_sized::<i32>()?, 10i32);
/// # Ok::<_, pod::Error>(())
/// ```
#[inline]
pub fn array() -> Builder<ArrayBuf> {
    Builder::array()
}

/// Construct a new [`Pod`] with a 128 word-sized array buffer.
///
/// # Examples
///
/// ```
/// use pod::Reader;
///
/// let mut pod = pod::buf::slice(&[0x7f; 32]);
/// assert_eq!(pod.read::<u32>()?, 0x7f7f7f7f);
/// # Ok::<_, pod::Error>(())
/// ```
#[inline]
pub fn slice(data: &[u8]) -> Slice<'_> {
    Slice::new(data)
}

/// Construct a new [`Pod`] with a dynamically sized buffer.
///
/// # Examples
///
/// ```
/// let mut pod = pod::dynamic();
/// pod.as_mut().write(10i32)?;
/// assert_eq!(pod.as_ref().read_sized::<i32>()?, 10i32);
/// # Ok::<_, pod::Error>(())
/// ```
#[inline]
#[cfg(feature = "alloc")]
pub fn dynamic() -> Builder<DynamicBuf> {
    Builder::dynamic()
}
