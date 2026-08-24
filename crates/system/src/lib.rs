//! Crate providing the necessary system integration for the audio system.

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
#[cfg(target_os = "linux")]
mod poll;
#[cfg(target_os = "linux")]
pub use self::poll::{ChangeInterest, Interest, Poll, PollEvent, Token};

#[cfg(target_os = "linux")]
mod event_fd;
#[cfg(target_os = "linux")]
pub use self::event_fd::EventFd;

#[cfg(target_os = "linux")]
mod timer_fd;
#[cfg(target_os = "linux")]
pub use self::timer_fd::TimerFd;

#[cfg(target_os = "linux")]
mod unix_stream;
#[cfg(target_os = "linux")]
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

// An apartment is a property of a thread, and more than one part of livemix
// reaches for COM on a thread of its own.
#[cfg(target_os = "windows")]
pub mod com;

/// Indicates if an I/O operation would block.
#[non_exhaustive]
pub enum WouldBlock {
    /// The operation would block.
    Yes,
    /// The operation would not block.
    No,
}
