//! [<img alt="github" src="https://img.shields.io/badge/github-udoprog/livemix-8da0cb?style=for-the-badge&logo=github" height="20">](https://github.com/udoprog/livemix)
//! [<img alt="crates.io" src="https://img.shields.io/crates/v/protocol.svg?style=for-the-badge&color=fc8d62&logo=rust" height="20">](https://crates.io/crates/protocol)
//! [<img alt="docs.rs" src="https://img.shields.io/badge/docs.rs-protocol-66c2a5?style=for-the-badge&logoColor=white&logo=data:image/svg+xml;base64,PHN2ZyByb2xlPSJpbWciIHhtbG5zPSJodHRwOi8vd3d3LnczLm9yZy8yMDAwL3N2ZyIgdmlld0JveD0iMCAwIDUxMiA1MTIiPjxwYXRoIGZpbGw9IiNmNWY1ZjUiIGQ9Ik00ODguNiAyNTAuMkwzOTIgMjE0VjEwNS41YzAtMTUtOS4zLTI4LjQtMjMuNC0zMy43bC0xMDAtMzcuNWMtOC4xLTMuMS0xNy4xLTMuMS0yNS4zIDBsLTEwMCAzNy41Yy0xNC4xIDUuMy0yMy40IDE4LjctMjMuNCAzMy43VjIxNGwtOTYuNiAzNi4yQzkuMyAyNTUuNSAwIDI2OC45IDAgMjgzLjlWMzk0YzAgMTMuNiA3LjcgMjYuMSAxOS45IDMyLjJsMTAwIDUwYzEwLjEgNS4xIDIyLjEgNS4xIDMyLjIgMGwxMDMuOS01MiAxMDMuOSA1MmMxMC4xIDUuMSAyMi4xIDUuMSAzMi4yIDBsMTAwLTUwYzEyLjItNi4xIDE5LjktMTguNiAxOS45LTMyLjJWMjgzLjljMC0xNS05LjMtMjguNC0yMy40LTMzLjd6TTM1OCAyMTQuOGwtODUgMzEuOXYtNjguMmw4NS0zN3Y3My4zek0xNTQgMTA0LjFsMTAyLTM4LjIgMTAyIDM4LjJ2LjZsLTEwMiA0MS40LTEwMi00MS40di0uNnptODQgMjkxLjFsLTg1IDQyLjV2LTc5LjFsODUtMzguOHY3NS40em0wLTExMmwtMTAyIDQxLjQtMTAyLTQxLjR2LS42bDEwMi0zOC4yIDEwMiAzOC4ydi42em0yNDAgMTEybC04NSA0Mi41di03OS4xbDg1LTM4Ljh2NzUuNHptMC0xMTJsLTEwMiA0MS40LTEwMi00MS40di0uNmwxMDItMzguMiAxMDIgMzguMnYuNnoiPjwvcGF0aD48L3N2Zz4K" height="20">](https://docs.rs/protocol)
//! [<img alt="manual" src="https://img.shields.io/badge/manual-livemix-e8590c?style=for-the-badge&logo=mdbook&logoColor=white" height="20">](https://udoprog.github.io/livemix/#/manual/)
//!
//! Pure Rust, `no_std`-compatible implementation of the
//! [PipeWire native protocol](https://docs.pipewire.org/page_native_protocol.html).
//!
//! <br>
//!
//! ## Overview
//!
//! * **Wire format** (platform-independent): message headers and framed
//!   payloads ([`types`]), interface opcodes ([`op`]), SPA/PipeWire identifiers
//!   ([`id`], [`ids`]), object and parameter definitions ([`object`], [`param`]),
//!   constants and bitflags ([`consts`], [`flags`]), key-value properties
//!   ([`Prop`], [`Properties`]), and shared-memory layout types ([`ffi`]).
//! * **Transport** (`std` + `unix`): `Connection`, which connects to a local
//!   PipeWire daemon over its Unix domain socket (honoring `PIPEWIRE_REMOTE`,
//!   `PIPEWIRE_RUNTIME_DIR`, and `XDG_RUNTIME_DIR`) and exchanges POD-encoded
//!   protocol messages with ancillary file descriptors.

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
#[cfg(all(feature = "std", unix))]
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
#[cfg(all(feature = "std", unix))]
mod connection;
#[cfg(all(feature = "std", unix))]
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
