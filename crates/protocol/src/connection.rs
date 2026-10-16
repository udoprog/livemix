use core::fmt;

use std::env;
use std::ffi::OsStr;
use std::io;
use std::os::fd::{AsRawFd, RawFd};
use std::path::PathBuf;

use pod::IntoRaw;
use pod::{AsSlice, Pod};
use system::{ChangeInterest, Interest, RecvBuf, SendBuf, UnixStream, WouldBlock};
use tracing::Level;

use crate::types::Header;
use crate::{Error, ErrorKind};

const ENVIRONS: &[&str] = &["PIPEWIRE_RUNTIME_DIR", "XDG_RUNTIME_DIR", "USERPROFILE"];
const DEFAULT_PIPEWIRE_REMOTE: &str = "pipewire-0";

impl AsRawFd for Connection {
    #[inline]
    fn as_raw_fd(&self) -> i32 {
        self.socket.as_raw_fd()
    }
}

/// A connection to a local pipewire server.
#[derive(Debug)]
pub struct Connection {
    socket: UnixStream,
    message_sequence: u32,
}

impl Connection {
    /// Open a connection to a local pipewire server.
    #[tracing::instrument]
    pub fn open() -> Result<Self, Error> {
        let socket = 'socket: {
            let owned;

            let pipewire_remote = match env::var_os("PIPEWIRE_REMOTE") {
                Some(pipewire_remote) => {
                    owned = pipewire_remote;
                    &owned
                }
                None => OsStr::new(DEFAULT_PIPEWIRE_REMOTE),
            };

            for environ in ENVIRONS.iter().copied() {
                let Some(path) = env::var_os(environ) else {
                    continue;
                };

                let mut path = PathBuf::from(path);
                path.push(pipewire_remote);

                match UnixStream::connect(&path) {
                    Ok(socket) => {
                        tracing::trace!("Connected to {}", path.display());
                        break 'socket socket;
                    }
                    Err(err) if err.kind() == io::ErrorKind::NotFound => {
                        continue;
                    }
                    Err(e) => return Err(Error::new(ErrorKind::ConnectionFailed(e))),
                }
            }

            return Err(Error::new(ErrorKind::NoSocket));
        };

        Ok(Self {
            socket,
            message_sequence: 0,
        })
    }

    /// A connection over a socket that is already open, such as one end of a
    /// socket pair.
    pub fn from_socket(socket: std::os::unix::net::UnixStream) -> Self {
        Self {
            socket: UnixStream::from_std(socket),
            message_sequence: 0,
        }
    }

    /// Set the connection to non-blocking mode.
    #[inline]
    pub fn set_nonblocking(&self, nonblocking: bool) -> Result<(), Error> {
        self.socket
            .set_nonblocking(nonblocking)
            .map_err(ErrorKind::SetNonBlockingFailed)?;
        Ok(())
    }

    /// Get the current interest for the connection.
    #[inline]
    pub fn interest(&self) -> Interest {
        self.socket.interest()
    }

    /// Return modified interest, if any.
    #[inline]
    pub fn modified(&mut self) -> ChangeInterest {
        self.socket.modified()
    }

    /// Send data to the server.
    pub fn send(&mut self, outgoing: &mut SendBuf) -> Result<(), Error> {
        match self.socket.write(outgoing) {
            // **Writing nothing is only a closed remote when there was
            // something to write.** A flush with an empty buffer writes zero
            // bytes and is the ordinary answer to a `POLLOUT` that arrives
            // after the last one was already served — the interest is
            // level-triggered and is only dropped once the loop gets around to
            // applying it — and a socket that could take nothing *right now*
            // has said so with `WouldBlock`. What is left is a socket which
            // accepted none of a non-empty buffer without blocking, which is
            // the peer having gone.
            Ok((0, WouldBlock::No)) if !outgoing.is_empty() => {
                Err(Error::new(ErrorKind::RemoteClosed))
            }
            Ok(..) => Ok(()),
            Err(e) => Err(Error::new(ErrorKind::SendFailed(e))),
        }
    }

    /// Receive file descriptors from the server.
    pub fn recv_with_fds(&mut self, recv: &mut RecvBuf, fds: &mut [RawFd]) -> Result<usize, Error> {
        match self.socket.read_with_fds(recv, fds) {
            Ok((0, 0, _)) => Err(Error::new(ErrorKind::RemoteClosed)),
            Ok((_, n, _)) => Ok(n),
            Err(e) => Err(Error::new(ErrorKind::ReceiveFailed(e))),
        }
    }

    /// Send an outgoing request.
    #[tracing::instrument(skip(self, pod), fields(remaining = outgoing.len()), ret(level = Level::TRACE))]
    pub fn request(
        &mut self,
        outgoing: &mut SendBuf,
        id: u32,
        op: impl IntoRaw<u8> + fmt::Display + fmt::Debug,
        pod: Pod<impl AsSlice>,
    ) -> Result<(), Error> {
        tracing::trace!("Request");

        let pod = pod.as_ref();
        let buf = pod.as_buf();

        let Ok(size) = u32::try_from(buf.len()) else {
            return Err(Error::new(ErrorKind::SizeOverflow));
        };

        let message_sequence = self.message_sequence;
        self.message_sequence = self.message_sequence.wrapping_add(1);

        let Some(header) = Header::new(id, op.into_raw(), size, message_sequence, 0) else {
            return Err(Error::new(ErrorKind::HeaderSizeOverflow { size }));
        };

        outgoing.push_bytes(&header)?;
        outgoing.extend_from_words(buf.as_bytes())?;
        self.socket.set_write_interest();
        Ok(())
    }
}
