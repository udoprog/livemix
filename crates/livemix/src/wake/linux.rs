use std::io;
use std::os::fd::{AsRawFd, RawFd};

use system::EventFd;

/// An eventfd, which is the whole of what a doorbell needs to be here.
///
/// A counter with a descriptor on it: writing adds, reading takes the total and
/// resets it. That the total is a count rather than a flag costs nothing, since
/// [`Wake::take`] only ever asks whether it was more than zero — and it is what
/// makes raising the doorbell a single write with nothing to synchronise.
pub(crate) struct Wake {
    event_fd: EventFd,
}

impl Wake {
    pub(crate) fn new() -> io::Result<Self> {
        let event_fd = EventFd::new(0)?;

        // Nonblocking, because taking happens on the audio thread after a poll
        // said *something* was ready, and the something is usually the graph. A
        // blocking read there would park the mixer on a door nobody rang.
        event_fd.set_nonblocking()?;
        Ok(Self { event_fd })
    }

    pub(crate) fn signal(&self) -> io::Result<()> {
        self.event_fd.write(1)?;
        Ok(())
    }

    pub(crate) fn take(&self) -> io::Result<bool> {
        Ok(self.event_fd.read()? > 0)
    }
}

/// What a poller registers, which is how the doorbell ends up inside the same
/// wait the graph is heard on rather than beside it.
impl AsRawFd for Wake {
    #[inline]
    fn as_raw_fd(&self) -> RawFd {
        self.event_fd.as_raw_fd()
    }
}
