use core::error;
use core::fmt;

#[cfg(feature = "std")]
use std::io;

#[cfg(feature = "alloc")]
use system::AllocError;

#[non_exhaustive]
pub struct Error {
    kind: ErrorKind,
}

impl Error {
    /// Create a new `Error` with the specified kind.
    #[inline]
    pub(crate) fn new(kind: ErrorKind) -> Self {
        Self { kind }
    }
}

impl error::Error for Error {
    #[inline]
    fn source(&self) -> Option<&(dyn error::Error + 'static)> {
        match &self.kind {
            ErrorKind::PodError(e) => Some(e),
            #[cfg(feature = "std")]
            ErrorKind::ConnectionFailed(e) => Some(e),
            #[cfg(feature = "std")]
            ErrorKind::SetNonBlockingFailed(e) => Some(e),
            #[cfg(feature = "std")]
            ErrorKind::SendFailed(e) => Some(e),
            #[cfg(feature = "std")]
            ErrorKind::ReceiveFailed(e) => Some(e),
            _ => None,
        }
    }
}

impl From<ErrorKind> for Error {
    #[inline]
    fn from(kind: ErrorKind) -> Self {
        Error::new(kind)
    }
}

impl From<pod::Error> for Error {
    #[inline]
    fn from(e: pod::Error) -> Self {
        Error::new(ErrorKind::PodError(e))
    }
}

#[cfg(feature = "alloc")]
impl From<AllocError> for Error {
    #[inline]
    fn from(e: AllocError) -> Self {
        Error::new(ErrorKind::AllocError(e))
    }
}

/// Several of these describe something going wrong with the *connection*, which
/// is the one part of this crate a target without a unix socket does not build.
/// They are left in place rather than gated one by one: the enum and its
/// `Display` would then have to agree about a dozen cfgs, and what is being said
/// is one thing said once.
#[cfg_attr(
    not(target_os = "linux"),
    allow(dead_code, reason = "only a connection can fail this way")
)]
#[derive(Debug)]
pub(crate) enum ErrorKind {
    PodError(pod::Error),
    #[cfg(feature = "std")]
    ConnectionFailed(io::Error),
    #[cfg(feature = "std")]
    SetNonBlockingFailed(io::Error),
    #[cfg(feature = "std")]
    SendFailed(io::Error),
    #[cfg(feature = "std")]
    ReceiveFailed(io::Error),
    RemoteClosed,
    NoSocket,
    SizeOverflow,
    HeaderSizeOverflow {
        size: u32,
    },
    #[cfg(feature = "alloc")]
    AllocError(AllocError),
}

impl fmt::Debug for Error {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.kind.fmt(f)
    }
}

impl fmt::Display for Error {
    #[inline]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.kind {
            ErrorKind::PodError(..) => write!(f, "Pod encoding error"),
            #[cfg(feature = "std")]
            ErrorKind::ConnectionFailed(..) => write!(f, "Connection failed"),
            #[cfg(feature = "std")]
            ErrorKind::SetNonBlockingFailed(..) => {
                write!(f, "Setting the socket to non-blocking failed")
            }
            #[cfg(feature = "std")]
            ErrorKind::SendFailed(..) => write!(f, "Send failed"),
            #[cfg(feature = "std")]
            ErrorKind::ReceiveFailed(..) => write!(f, "Receive failed"),
            ErrorKind::RemoteClosed => write!(f, "Remote server closed the connection"),
            ErrorKind::NoSocket => write!(f, "No socket to connect to found"),
            ErrorKind::SizeOverflow => write!(f, "Size overflow"),
            ErrorKind::HeaderSizeOverflow { size } => write!(f, "Header size {size} overflow"),
            #[cfg(feature = "alloc")]
            ErrorKind::AllocError(ref e) => e.fmt(f),
        }
    }
}
