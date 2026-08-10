//! Crate providing the necessary system integration for the audio system.

#![no_std]

#[cfg(feature = "alloc")]
extern crate alloc;

#[cfg(feature = "std")]
extern crate std;

mod poll;
pub use self::poll::{ChangeInterest, Interest, Poll, PollEvent, Token};

mod event_fd;
pub use self::event_fd::EventFd;

mod timer_fd;
pub use self::timer_fd::TimerFd;

mod unix_stream;
pub use self::unix_stream::UnixStream;

#[cfg(feature = "std")]
mod interfaces;
#[cfg(feature = "std")]
pub use self::interfaces::{Interface, interfaces};

mod buf;
pub use self::buf::{AllocError, RecvBuf, SendBuf};

/// Indicates if an I/O operation would block.
#[non_exhaustive]
pub enum WouldBlock {
    /// The operation would block.
    Yes,
    /// The operation would not block.
    No,
}
