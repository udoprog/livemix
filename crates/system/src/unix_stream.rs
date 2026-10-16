use core::mem::{self, MaybeUninit};
use core::ptr;

use std::io;
use std::io::Write;
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::UnixStream as StdUnixStream;
use std::path::Path;

use crate::WouldBlock;
use crate::buf::{RecvBuf, SendBuf};
use crate::poll::{ChangeInterest, Interest};

const MAX_WRITE_SIZE: usize = 4096;

/// A connection to a local pipewire server.
#[derive(Debug)]
pub struct UnixStream {
    socket: StdUnixStream,
    interest: Interest,
    modified: ChangeInterest,
}

impl UnixStream {
    /// Open a connection to a local pipewire server.
    pub fn connect(path: impl AsRef<Path>) -> io::Result<Self> {
        Ok(Self {
            socket: StdUnixStream::connect(path)?,
            interest: Interest::READ | Interest::HUP | Interest::ERROR,
            modified: ChangeInterest::Unchanged,
        })
    }

    /// Wrap a socket that is already open, such as one end of a socket pair.
    pub fn from_std(socket: StdUnixStream) -> Self {
        Self {
            socket,
            interest: Interest::READ | Interest::HUP | Interest::ERROR,
            modified: ChangeInterest::Unchanged,
        }
    }

    /// Set that the socket is interested in writing.
    #[inline]
    pub fn set_write_interest(&mut self) {
        self.modified |= self.interest.set(Interest::WRITE);
    }

    /// Set the connection to non-blocking mode.
    #[inline]
    pub fn set_nonblocking(&self, nonblocking: bool) -> io::Result<()> {
        self.socket.set_nonblocking(nonblocking)
    }

    /// Get the current interest for the connection.
    #[inline]
    pub fn interest(&self) -> Interest {
        self.interest
    }

    /// Return modified interest, if any.
    #[inline]
    pub fn modified(&mut self) -> ChangeInterest {
        self.modified.take()
    }

    /// Send data to the server.
    pub fn write(&mut self, outgoing: &mut SendBuf) -> io::Result<(usize, WouldBlock)> {
        // Keep track of how much we've sent to limit the amount of time we
        // spend sending.
        let mut total = 0;
        let mut sent = MAX_WRITE_SIZE;

        loop {
            if outgoing.is_empty() {
                self.modified |= self.interest.unset(Interest::WRITE);
                return Ok((total, WouldBlock::No));
            }

            let bytes = outgoing.as_bytes();
            let bytes = bytes.get(..bytes.len().min(sent)).unwrap_or_default();

            match self.socket.write(bytes) {
                Ok(0) => {
                    return Ok((total, WouldBlock::No));
                }
                Ok(n) => {
                    debug_assert!(
                        n <= bytes.len(),
                        "Socket write returned more bytes than available in the buffer"
                    );

                    // SAFETY: We trust the returned value `n` as the number of
                    // bytes read constained by the number of bytes available.
                    unsafe {
                        outgoing.advance_read_bytes(n);
                    }

                    sent -= n;
                    total += n;

                    if sent == 0 {
                        return Ok((total, WouldBlock::No));
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    return Ok((total, WouldBlock::Yes));
                }
                Err(e) => {
                    return Err(e);
                }
            }
        }
    }

    /// Receive data and file descriptors from the peer.
    pub fn read_with_fds(
        &mut self,
        recv: &mut RecvBuf,
        fds: &mut [RawFd],
    ) -> io::Result<(usize, usize, WouldBlock)> {
        const {
            assert!(mem::align_of::<MaybeUninit<[u64; 64]>>() >= mem::align_of::<libc::cmsghdr>());
        }

        let fd_size = mem::size_of_val(fds);
        let size = unsafe { libc::CMSG_SPACE(fd_size as u32) as usize };

        let mut buf = MaybeUninit::<[u64; 64]>::uninit();
        assert!(mem::size_of_val(&buf) >= size);

        let mut iov = libc::iovec {
            iov_base: ptr::null_mut(),
            iov_len: 0,
        };

        let mut msghdr = unsafe { mem::zeroed::<libc::msghdr>() };

        // SAFETY: every call below is a C API used as intended, and every
        // pointer walked out of the ancillary buffer is checked before it is
        // read.
        unsafe {
            // SAFETY: This is the only point which writes to the buffer, all
            // subsequent reads are aligned which only depends on the read cursor.
            let bytes = recv.as_bytes_mut().map_err(io::Error::other)?;

            iov.iov_base = bytes.as_mut_ptr().cast();
            iov.iov_len = bytes.len();

            msghdr.msg_name = ptr::null_mut();
            msghdr.msg_namelen = 0;
            msghdr.msg_iov = &mut iov;
            msghdr.msg_iovlen = 1;
            msghdr.msg_control = &mut buf as *mut _ as *mut libc::c_void;
            msghdr.msg_controllen = size;

            // `MSG_CMSG_CLOEXEC` covers the descriptors arriving in the
            // control message, which is the whole reason this is a `recvmsg`
            // at all: PipeWire passes memfds and activation eventfds this
            // way, and without the flag every one of them would outlive the
            // process image that received it.
            let n = libc::recvmsg(
                self.socket.as_raw_fd(),
                &mut msghdr as *mut _,
                libc::MSG_CMSG_CLOEXEC,
            );

            if n < 0 {
                match io::Error::last_os_error() {
                    e if e.kind() == io::ErrorKind::WouldBlock => {
                        return Ok((0, 0, WouldBlock::Yes));
                    }
                    e => {
                        return Err(e);
                    }
                }
            }

            let n = n as usize;

            debug_assert!(
                n <= bytes.len(),
                "Socket read returned more bytes than available in the buffer"
            );

            // SAFETY: We trust the returned value `n` as the number of bytes
            // read and therefore written into the buffer.
            recv.advance_written_bytes(n);

            // Walk the ancillary data buffer and copy the raw descriptors
            // from it into the output buffer.
            let mut n_fds = 0usize;
            let mut cur = libc::CMSG_FIRSTHDR(&mut msghdr as *mut _);

            while let Some(c) = cur.as_ref() {
                if c.cmsg_level == libc::SOL_SOCKET && c.cmsg_type == libc::SCM_RIGHTS {
                    let data_ptr = libc::CMSG_DATA(c);
                    let data_offset = data_ptr.offset_from((c as *const libc::cmsghdr).cast());

                    debug_assert!(data_offset >= 0);

                    let data_byte_count = c.cmsg_len - data_offset as usize;

                    debug_assert!(c.cmsg_len as isize >= data_offset);
                    debug_assert!(data_byte_count.is_multiple_of(mem::size_of::<RawFd>()));

                    let rawfd_count = (data_byte_count / mem::size_of::<RawFd>()) as usize;
                    let fd_ptr = data_ptr.cast::<RawFd>();

                    for i in 0..rawfd_count {
                        fds[n_fds] = ptr::read_unaligned(fd_ptr.add(i));
                        n_fds += 1;
                    }
                }

                cur = libc::CMSG_NXTHDR(&mut msghdr as *mut _, cur);
            }

            Ok((n, n_fds, WouldBlock::No))
        }
    }
}

impl AsRawFd for UnixStream {
    #[inline]
    fn as_raw_fd(&self) -> i32 {
        self.socket.as_raw_fd()
    }
}
