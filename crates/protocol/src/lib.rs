#![no_std]

#[cfg(feature = "alloc")]
extern crate alloc;

#[cfg(feature = "std")]
extern crate std;

pub(crate) mod macros;

pub(crate) mod error;
pub use self::error::Error;
use self::error::ErrorKind;

#[cfg(feature = "std")]
mod connection;
#[cfg(feature = "std")]
pub use self::connection::Connection;

pub mod types;

pub mod consts;
pub mod op;

#[cfg(feature = "alloc")]
pub mod ids;

pub mod flags;
pub mod id;
pub mod object;
pub mod param;

pub mod prop;
pub use self::prop::Prop;

mod properties;
pub use self::properties::Properties;

pub mod ffi;
