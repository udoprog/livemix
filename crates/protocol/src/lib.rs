#![no_std]

#[cfg(feature = "alloc")]
extern crate alloc;

#[cfg(feature = "std")]
extern crate std;

pub(crate) mod macros;

pub(crate) mod error;
pub use self::error::Error;
// Only the connection below builds one of these; everything else here answers
// with a value or with nothing at all, because a wire format that cannot be read
// is a message that is not there rather than an error to carry.
#[cfg(all(feature = "std", target_os = "linux"))]
use self::error::ErrorKind;

// **The one part of this crate that is not the wire format.** Everything else
// here describes what PipeWire's messages *are*, which is the same description
// on every machine; this is the unix socket they travel over, and it is written
// against `std::os::fd` and the linux half of `system`.
//
// Gated so that the format can be built and tested anywhere while the transport
// stays where it can exist. That is not a limitation being worked around: a
// Windows build has no PipeWire daemon to connect to, and the backend that would
// have used this is compiled out of livemix on that target for the same reason.
#[cfg(all(feature = "std", target_os = "linux"))]
mod connection;
#[cfg(all(feature = "std", target_os = "linux"))]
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
