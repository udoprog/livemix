//! [<img alt="github" src="https://img.shields.io/badge/github-udoprog/livemix-8da0cb?style=for-the-badge&logo=github" height="20">](https://github.com/udoprog/livemix)
//! [<img alt="crates.io" src="https://img.shields.io/crates/v/system.svg?style=for-the-badge&color=fc8d62&logo=rust" height="20">](https://crates.io/crates/system)
//! [<img alt="docs.rs" src="https://img.shields.io/badge/docs.rs-system-66c2a5?style=for-the-badge&logoColor=white&logo=data:image/svg+xml;base64,PHN2ZyByb2xlPSJpbWciIHhtbG5zPSJodHRwOi8vd3d3LnczLm9yZy8yMDAwL3N2ZyIgdmlld0JveD0iMCAwIDUxMiA1MTIiPjxwYXRoIGZpbGw9IiNmNWY1ZjUiIGQ9Ik00ODguNiAyNTAuMkwzOTIgMjE0VjEwNS41YzAtMTUtOS4zLTI4LjQtMjMuNC0zMy43bC0xMDAtMzcuNWMtOC4xLTMuMS0xNy4xLTMuMS0yNS4zIDBsLTEwMCAzNy41Yy0xNC4xIDUuMy0yMy40IDE4LjctMjMuNCAzMy43VjIxNGwtOTYuNiAzNi4yQzkuMyAyNTUuNSAwIDI2OC45IDAgMjgzLjlWMzk0YzAgMTMuNiA3LjcgMjYuMSAxOS45IDMyLjJsMTAwIDUwYzEwLjEgNS4xIDIyLjEgNS4xIDMyLjIgMGwxMDMuOS01MiAxMDMuOSA1MmMxMC4xIDUuMSAyMi4xIDUuMSAzMi4yIDBsMTAwLTUwYzEyLjItNi4xIDE5LjktMTguNiAxOS45LTMyLjJWMjgzLjljMC0xNS05LjMtMjguNC0yMy40LTMzLjd6TTM1OCAyMTQuOGwtODUgMzEuOXYtNjguMmw4NS0zN3Y3My4zek0xNTQgMTA0LjFsMTAyLTM4LjIgMTAyIDM4LjJ2LjZsLTEwMiA0MS40LTEwMi00MS40di0uNnptODQgMjkxLjFsLTg1IDQyLjV2LTc5LjFsODUtMzguOHY3NS40em0wLTExMmwtMTAyIDQxLjQtMTAyLTQxLjR2LS42bDEwMi0zOC4yIDEwMiAzOC4ydi42em0yNDAgMTEybC04NSA0Mi41di03OS4xbDg1LTM4Ljh2NzUuNHptMC0xMTJsLTEwMiA0MS40LTEwMi00MS40di0uNmwxMDItMzguMiAxMDIgMzguMnYuNnoiPjwvcGF0aD48L3N2Zz4K" height="20">](https://docs.rs/system)
//! [<img alt="manual" src="https://img.shields.io/badge/manual-livemix-e8590c?style=for-the-badge&logo=mdbook&logoColor=white" height="20">](https://udoprog.github.io/livemix/#/manual/)
//!
//! Low-level OS and platform integration primitives for `livemix` and its
//! audio backends.
//!
//! <br>
//!
//! ## Overview
//!
//! * **Unix I/O primitives** (`unix`): `Poll`, `EventFd`, `TimerFd`, and
//!   `UnixStream` (with ancillary file descriptor passing) used by the PipeWire
//!   backend.
//! * **Buffered I/O** (all platforms): [`RecvBuf`], [`SendBuf`], and
//!   [`WouldBlock`] for non-blocking framed socket transfers.
//! * **Cross-platform helpers** (`std`):
//!   * `Wake`: a non-blocking wakeup doorbell that integrates with an audio
//!     backend's native wait loop.
//!   * `interfaces`: enumerates active local network interfaces and bindable IP
//!     addresses.
//!   * `identity`: queries the current process user name and host name.
//! * **Windows helpers** (`windows`): `com` thread apartment initialization.

#![no_std]

#[cfg(feature = "alloc")]
extern crate alloc;

#[cfg(feature = "std")]
extern crate std;

// **Everything below is Linux, and says so.** A poller, an eventfd, a timerfd
// and a unix socket are not four things that happen to be implemented with
// Linux syscalls — they *are* Linux syscalls, and the only thing in livemix that
// asks for them is the PipeWire backend, which is Linux by construction.
//
// Gated rather than left to fail, because the crate is in the workspace whatever
// is being built: unguarded, a `cargo check` on Windows stopped here rather than
// on anything to do with the target, and every one of the fifty-odd errors was
// this crate being asked for a `libc` that has no `epoll` in it.
#[cfg(unix)]
mod poll;
#[cfg(unix)]
pub use self::poll::{ChangeInterest, Interest, Poll, PollEvent, Token};

#[cfg(unix)]
mod event_fd;
#[cfg(unix)]
pub use self::event_fd::EventFd;

#[cfg(unix)]
mod timer_fd;
#[cfg(unix)]
pub use self::timer_fd::TimerFd;

#[cfg(unix)]
mod unix_stream;
#[cfg(unix)]
pub use self::unix_stream::UnixStream;

mod buf;
pub use self::buf::{AllocError, RecvBuf, SendBuf};

// The two things here every target has an answer for. Both need `std`.
#[cfg(feature = "std")]
mod wake;
#[cfg(feature = "std")]
pub use self::wake::Wake;

#[cfg(feature = "std")]
mod interfaces;
#[cfg(feature = "std")]
pub use self::interfaces::{Interface, interfaces};

#[cfg(feature = "std")]
pub mod identity;

// An apartment is a property of a thread, and more than one part of livemix
// reaches for COM on a thread of its own.
#[cfg(windows)]
pub mod com;

/// Indicates if an I/O operation would block.
#[non_exhaustive]
pub enum WouldBlock {
    Yes,
    No,
}
