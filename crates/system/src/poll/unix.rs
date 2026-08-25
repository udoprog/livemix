use core::mem;

use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};

use libc::{
    EPOLL_CTL_ADD, EPOLL_CTL_DEL, EPOLL_CTL_MOD, epoll_create1, epoll_ctl, epoll_event, epoll_wait,
};

use crate::poll::{Interest, PollEvent, Token};

/// The most events one [`Poll::poll`] will take from the kernel.
///
/// The scratch it reads into is on the stack, so this is what a call costs
/// whether or not anything is ready; a caller's own array is what actually
/// decides how many it gets.
pub const MAX_EVENTS: usize = 16;

/// A poll structure.
pub struct Poll {
    fd: OwnedFd,
}

impl Poll {
    /// Construct a new poll wrapper.
    pub fn new() -> io::Result<Self> {
        unsafe {
            // See `EventFd::new`: nothing this process launches, or becomes,
            // inherits the epoll it was watching with.
            let fd = epoll_create1(libc::EPOLL_CLOEXEC);

            if fd == -1 {
                return Err(io::Error::last_os_error());
            }

            Ok(Self {
                fd: OwnedFd::from_raw_fd(fd),
            })
        }
    }

    /// Set the poller to non-blocking mode.
    pub fn set_nonblocking(&self, nonblocking: bool) -> io::Result<()> {
        // SAFETY: We're just using c-apis as intended.
        unsafe {
            let flags = libc::fcntl(self.fd.as_raw_fd(), libc::F_GETFL);

            if flags == -1 {
                return Err(io::Error::last_os_error());
            }

            let new_flags = if nonblocking {
                flags | libc::O_NONBLOCK
            } else {
                flags & !libc::O_NONBLOCK
            };

            if libc::fcntl(self.fd.as_raw_fd(), libc::F_SETFL, new_flags) == -1 {
                return Err(io::Error::last_os_error());
            }

            Ok(())
        }
    }

    /// Add interest for a file descriptor.
    pub fn add(&self, fd: RawFd, token: Token, interest: Interest) -> io::Result<()> {
        // SAFETY: We're just using c-apis as intended.
        unsafe {
            let mut ev: epoll_event = mem::zeroed();

            ev.events = interest.as_u32();
            ev.u64 = token.0;

            if epoll_ctl(self.fd.as_raw_fd(), EPOLL_CTL_ADD, fd.as_raw_fd(), &mut ev) == -1 {
                return Err(io::Error::last_os_error());
            }

            Ok(())
        }
    }

    /// Modify interest for the given file descriptor.
    pub fn modify(&self, fd: RawFd, token: Token, interest: Interest) -> io::Result<()> {
        // SAFETY: We're just using c-apis as intended.
        unsafe {
            let mut ev: epoll_event = mem::zeroed();

            ev.events = interest.as_u32();
            ev.u64 = token.0;

            if epoll_ctl(self.fd.as_raw_fd(), EPOLL_CTL_MOD, fd.as_raw_fd(), &mut ev) == -1 {
                return Err(io::Error::last_os_error());
            }

            Ok(())
        }
    }

    /// Take a file descriptor back out of the poll set.
    ///
    /// **A descriptor has to leave before it is closed.** Closing one that is
    /// still registered is not an error, but the registration only goes with it
    /// if this is the last handle on the open file description — and a
    /// descriptor duplicated anywhere leaves the set holding a stale entry that
    /// wakes the loop for nothing it can name.
    ///
    /// No token and no interest, unlike [`Poll::add`] and [`Poll::modify`]:
    /// `EPOLL_CTL_DEL` ignores the event, so asking for them would be asking the
    /// caller to reconstruct something nothing reads. `&self` for the same
    /// reason those two take it — the set is the kernel's.
    pub fn remove(&self, fd: RawFd) -> io::Result<()> {
        // SAFETY: We're just using c-apis as intended. The event is ignored for
        // a delete, but Linux before 2.6.9 faulted on a null one and the kernel
        // still documents it as required.
        unsafe {
            let mut ev: epoll_event = mem::zeroed();

            if epoll_ctl(self.fd.as_raw_fd(), EPOLL_CTL_DEL, fd.as_raw_fd(), &mut ev) == -1 {
                return Err(io::Error::last_os_error());
            }

            Ok(())
        }
    }

    /// Poll for the next events.
    ///
    /// At most [`MAX_EVENTS`] are taken from the kernel per call, and never more
    /// than `out` can hold — a caller that wants a whole wakeup at once has to
    /// pass an array as long as it expects, since a batch cut short here leaves
    /// the rest to the *next* call, which for anything ordering its work within
    /// one wakeup is a different thing entirely.
    pub fn poll(&self, out: &mut [PollEvent], timeout: i32) -> io::Result<usize> {
        // SAFETY: We're ensuring safety through type invariants.
        unsafe {
            let mut events = [mem::zeroed(); MAX_EVENTS];
            let len = events.len().min(out.len());

            let ready = epoll_wait(
                self.fd.as_raw_fd(),
                events.as_mut_ptr(),
                len as i32,
                timeout,
            );

            if ready == -1 {
                return Err(io::Error::last_os_error());
            }

            if ready == 0 {
                return Ok(0);
            }

            let n = ready as usize;

            let valid = events.get(..n).unwrap_or_default();

            for (e, o) in valid.iter().zip(out) {
                *o = PollEvent {
                    token: Token(e.u64),
                    interest: Interest(e.events),
                };
            }

            Ok(n)
        }
    }
}

impl AsRawFd for Poll {
    #[inline]
    fn as_raw_fd(&self) -> RawFd {
        self.fd.as_raw_fd()
    }
}
